import { orgNavigationTooltip } from '../shell/orgnavigationbindings'
import { canonPiles, pruneRetiredView, viewPiles, viewHidden, canvasTargets } from './canvaslayout'
import { advanceSprings, nextGhosts } from './foldghost'
import { expandCollapsedSubtrees, getCollapsedSubtrees, pruneCollapsedView, subtreeFoldInfo, toggleCollapsedSubtree, useCollapsedSubtrees } from './subtreefold'
import { askHidden, useSubmittedAsks } from '../asksubmitted'
import { hireAutoFocusOn } from '../hirefocus'
import { projectBunches, projectBunchLink, projectBunchInsertion, type ProjectBunch } from './projectbunch'
import { projectBunchesOn, useProjectBunches, projectBunchRearrangeOn, useProjectBunchRearrange } from './projectbunchprefs'
import { projectBunchRotation, withProjectBunchRotation, type BunchRotation } from './projectbunchmove'
import { CanvasBackground } from './canvasbackground'
import { publishEpicCanvas } from '../epic/tap'
import { fastModeSupported } from './fastmode'
import { MoveGhost, moveGhostOffset } from './moveghost'
import { QueuedModelBadge } from './nextturn'
import { userGesture } from '../historyapi'
import { historyUndo } from '../historyregistry'
import { toggleAgentHalt } from './haltcontrol'
import { withPendingOrder, type PendingOrder, type ReorderSlot } from './pendingorder'
import { captureDraftDeskFocus, restoreDraftDeskKeyboard, type DraftDeskFocus } from './draftfocus'
import { useAppRead } from '../appfeed'
import { useOrgHireProviders } from '../orghire'
import { adoptPinLayer, canvasBox, readPinSurfaces, usePinSurfaces, pinSnapId, onViewportGeometry } from './pinspace'
import { closeSavedWindow, renameWindowRows, restoredAgent, restoredWindows, savedDeskIdentities } from '../windowlayout'
import type { WindowRestore } from '../windowlayout'
import { baseKind, instanceKind, instanceTarget, isInstanceKind } from '../modalkinds'
import { placedInstance, useModalInstances } from './modalinstances'
import { useCanvasAttract } from '../attract/canvas'
import { useAttractRefuseQuestions } from '../attract/pref'
import { registerStallCounts } from '../stallwatch'
import { noteStallZoom } from '../stallactions'
import { reportAttract } from '../streamrooms'
import type { AttractPanel } from '../attract/canvas'
import type { ReleaseVia } from '../attract/attract'
import { detachedPanel, revealDetachedDocument, revealSurface } from '../windowlife'
import { intersectsViewport, ViewportPath, worldViewport } from './viewport'
import type { WorldRect } from './viewport'
import { renameDrafts } from '../draftstore'
import { moveDeskMemory } from './desktabs'
import { treePresence, sweepAbsentDrafts, sweepAbsentPreferences } from '../treepresence'
import { treeSelections } from '../treeselection'
import { buttonAgentOf, onButtonAgent, setButtonAgent } from '../buttoncolours'
import { agentFocusHistory, NavigationDeskMemory, orgNavigationTarget, type OrgDirection } from './keyboardnavigation'
import { retiredFronts, savedTreeSelection } from './treeselection'
import type { TreeBrowse } from '../treeview'
import { AttentionDeskWindows } from '../attention/deskwindows'
import type { AttentionPanelProps } from '../attention/deskwindows'
import { DeskHosts, revealExistingDesk, useDeskActionsNow } from './deskhosts'
import { normalizeUserEnteredName } from './nameinput'
import { formatOpWarnings, ownEffort, seatEffortLevels, seatHarness, useHireTierLimitWarnings } from './staffingoptions'
import { newHirePlacement, useNewHirePosition } from '../hireposition'
// canvas/OrgCanvas.tsx — the canvas core: the OrgCanvas component itself —
// camera (pan/zoom/springs/follow), tree layout orchestration, wires and
// mail sparks, node dragging and re-parenting, the retired/crowd piles, the
// HUD and agent tray, and the modal wiring. Extracted verbatim from
// Canvas.tsx in the phase-3 split.

import { memo, Fragment, useCallback, useLayoutEffect, useEffect, useMemo, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import type { ReactNode } from 'react'
import type { AccountRegistryPayload, AudienceGrant, HubFeed, HubThread, OpResult, ProviderInfo, ToastFn, TreeNode, TreePayload, Watchdog } from '../types'
import { audienceAction, getAccountRegistry, getProviders, orgInboxRead, orgThreadAction, reorderNode } from '../api'
import { useAgyModelsRefresh, museEffortLevels } from './shared'
import { ringReorderSlot, type RingReorderSlot } from './ringreorder'
import { ReorderMarker, rowReorderSlot } from './reorderpreview'
import { hireDisabledReason, hireTierDisabledReason, hireTierLimitWarning } from './shared'
import {
  AddIcon, ChevronLeftIcon, ChevronRightIcon, FrozenIcon,
  FullscreenIcon, PublicIcon, RemoveIcon, ViewListIcon,
} from '../icons'
import {
  ALL_TIER_SEAT, hireTierOffer, anyTierSeat, attentionPip, setOfferedConditionalTiers, setOfferedClaudeTiers, setMuseProvider, useMuseHire, MUSE_TIERS, bySeatDesc, orderAntigravityTiers, MUSE_TIER_LETTER, MUSE_TIER_SEAT, CODEX_TIER_LETTER, CODEX_TIER_SEAT, CODEX_TIERS, DOG_H, DOG_W, DRAFT, ease, edgeJumpPlacement, type EJForm, EXTERN, EXTERN_WEAK, familyOffer, inboxDropAction, inboxDropHint, type InboxDragMode, isTopLevel, orgInboxLines, orgInboxTileTitle, orgInboxActingLine, providersWithAccounts, flatten, fmtCredits, ANTIGRAVITY_TIER_LETTER, ANTIGRAVITY_TIER_SEAT, ANTIGRAVITY_TIERS, hireOf, INBOX, INBOX_H, modelChoiceLabel, modelChoiceTitle, useShowLegacyModels, jumpTo, layout, NODE_H, NODE_W, noteTierModels, langserverTierIds, openrouterTierIds, orgPxc, presenceOfHires, segD, setLangServerTiers, setOpenRouterTiers,
  cardFurniture, draftOpeningGrant, placeOrgInbox, providerOf, PROVIDER_LABEL, savedView, saveView, segPoint, setCatalogTiers, sizeOf, smooth, SPRING_C, SPRING_K, startView, startZoomOn, TIER_LETTER, TIER_SEAT, tierLabel, TIERS, chartLayoutOf, useChartLayout, useCrowdPiles, useHideRetired, USER, USER_H,
  canvasOwner, fairQueueLinks, peerLinkPairs, peerOrder, ringInsertSide, treeParents, USER_W, withDraftTree, withPendingMoves, Z_DESK, Z_MAX, Z_MINI, EJ_FULL, EJ_H, type EJRect,
} from './shared'
import type {
  CanvasNode, DraftScope, DraftState, FamilyOffer, HireProviders, MailEvent, MailLinkFn,
  HireState, OpFn, Pile, Pt, Seg, Spring, StreamEvent, View, WorkLinkFn,
} from './shared'
import { grantLimits } from './creditgrant'
import { DeskChat, DestinationBusy, OrgKillswitchContext, TrayStatus } from './desk'
import type { DeskChatProps } from './desk'
import { readQuickChat, rememberHire } from '../quickchat'
import { OrgDefaultEffort, resolveOrgDefault } from './effort'
import { EFFORT_LEVELS } from './effortlevels'
import { TempDeskModal } from './tempdesk'
import { FirstUseGuide, firstUseToken, firstUseCancel, firstUseHired, useFirstUse } from './firstuse'
import { PhoneCard, PhonePanelHost } from './phonelink'
import { InviteFileDialogHost } from './invitefiledialog'
import { useDoc } from './docs'
import type { LoadedDoc } from './docs'
import { AgentGalleryModal } from './gallery'
import { openReaders, pickReader } from './readers'
import { ForegroundViewContext, mailRefTarget, useRefRoutes } from './reflinks'
import type { ResolvedRef } from './reflinks'
import type { TypedRef } from './workrefs'
import { hasUnseenUserMention, liveMentionCandidatesFromTree, noteKnownOrg, registerOrgInboxOpener, setOrgMentionCandidates, useSeenMentions } from './agentmentions'
import { dragReleaseMissed } from './dragrelease'
import { THREAD_CHIP, THREAD_FOLD, setHubThreads, sparkBoxNode, threadChipDropAction, threadChipId, threadChips, threadDropHint, threadLines, threadPeer, threadQueueLinks, tileThreadChoice } from './hubthreads'
import { setFeedsScreenOrg, setHubFeeds } from './feedrefs'
import { HubThreadChips } from './hubthreadsui'
import { HubFeedChips } from './feedchips'
import { FEED_FOLD, feedChipId, feedChips, feedLitAgents } from './feedchipids'
import { setNetRoster } from './netmentions'
import { NodeInboxModal, OrgInboxModal } from './mail'
import { AgentDocketModal } from './agentdocket'
import { ProjectSlotsModal } from './slotspanel'
import { ProjectListenersModal } from './listenerspanel'
import { AgentSurfaceRoutesProvider } from './panelcorner'
import { DeskDogsProvider } from './deskdogs'
import type { DeskDogs } from './deskdogs'
import type { AgentPanelKind, AgentSurfaceRoutes } from './panelcorner'
import { liveTeamCount, TeamListNavigation, TeamListOrder, TeamModal } from './team'
import { NodeConfig, PilePicker, WatchdogPanel } from './modals'
import { draftHarness } from './agentharness'
import { raiseTools } from './toolswitches'
import { chooseAccountText, hireAccount, hireAwaitsAccount, hireNeedsChoice } from './hireaccount'
import { DraftNode, NodeSquare, UserNode } from './cards'
import { RetiredBadge } from './retiredbadge'
import type { DraftForm, DraftNodeProps } from './cards'
import { addPin, clampRect, deskPinDefault, PinLayer, prunePins, removePin, renamePin, showPin, usePins } from './pins'
import type { PinRect } from './pins'
import { clearRegion, fitZoom } from './clearRect'
import type { Region } from './clearRect'
import { isCompact, isMobile, MaybePortal, sheetGate } from '../mobile'
import { dropConvo, renameConvo } from '../convo'
import { useSettingsAsk } from './settingskit'
import type { SettingsTarget } from './settingskit'
import { closeFloatingPanels, closeIfCentred, forgetModalOpen, onCloseFloating, isModalPinned, ModalOverPins, modalPinKey, PinFrame, pinModal, readModalPins, toggleNodePanel, toggleOrRaiseModal, readModalOpen, renameModalInstances, requestSurfaceAction, usePersistedModalOpen, revealOpenPanel } from './modalpin'
import { freeInsets, useCanvasAnchor } from './canvasanchor'
import { useFitAroundPins } from './fitpins'
import { glWiresAllowed, readWireStyles, sparkPoint, useGlWires } from './glwires'
import type { WireStyles, Wire } from './glwires'
import { ActiveAgentsFilter, AgentTray, trayRows } from './agenttray'
import { agentRows } from '../attention/AgentDeskPanel'
import type { TrayRow } from './agenttray'
import type { AgentListSource } from '../QuickChatBox'
import { NodeDetailGate } from './nodedetailgate'
import { contextMenuBelongsTo, ObjectMenuBoundary, useContextMenu } from './contextmenu'
import type { ContextMenuHandle, MenuEntry } from './contextmenu'
import { AgentRetireConfirm, agentMenuEntries, continueFrozenOnAccount } from './agentmenu'
import { isProject, ProjectSquare } from './projectcard'
import { ProjectDesk, projectDeskTabs, ProjectDeskModal, ProjectInboxModal } from './projectdesk'
import { PROJECT_DESK_PRESS } from './deskpress'
import type { ProjectDeskTab } from './projectdesk'
import { PROJECT_DRAFT, ProjectDraftNode, projectDraftSteps } from './newproject'
import { scratchFolderAction } from '../scratch-folder'
import { AgentNavProvider, agentNavProps, agentTooltipProps, useProvideAgentNav } from './agentnav'
import { agentLinkChat, chatTargetFor, mailLinkToChat } from '../mailboxpref'
import type { AgentTooltipInfo } from './agentnav'
import { TierChip, nodeTierOf } from './identity'
import { ObjectNavProvider } from './objectnav'
import { ObjectNavHost } from './objectnavhost'
import { WatchdogCanvasCards, WatchdogGroup, WATCHDOG_CARD_LIMIT, WATCHDOG_GROUP_W } from './watchdoggroup'
import { useWatchdogDetail } from './watchdogdetail'
import { WatchdogLink } from './watchdoglink'
import type { RetireKind } from './agentmenu'
import { openPortable } from '../portable'
import { useSurfaceDocument } from '../popout'
import { InboxReplaceConfirm, ThreadDropConfirm } from './inboxreplace'
import { setAttentionLayout } from '../attention/mode'
import { mainWindowShown, watchMainWindow } from '../mainwindow'
import type { CanvasShortcutRef } from '../shell/appshortcuts'
import { projectLineLanes, slotLinks } from './slots'
import { isUserName } from './username'
import { dogClick, withRoutedDogs } from './userdogroute'
import { listenerLinks, listenersLive } from './listeners'
import type { ListenerLive } from './listeners'
import { projectHeaderFacts } from './projectheaderfacts'
import type { ProjectLine, SlotLease } from './slots'

/** What the org host hands a view rendered in its slot. Every field is
 *  something this component already holds, which is the point: a sibling view
 *  gets the canvas's map, layout and routes WITHOUT the map or the handler
 *  closures being hoisted into App. */
export interface OrgSlotContext {
  slug: string
  tree: TreePayload
  op: OpFn
  toast: ToastFn
  map: Map<string, CanvasNode>
  /** the LIVE layout position — `springs` if the camera has settled there,
   *  else the layout target, so it answers before the springs settle.
   *  ⚠ FOR ORDER ONLY: a view uses it to read left-to-right exactly as the
   *  canvas draws, and must not treat it as a place to put anything. */
  posOf: (id: string) => Pt | undefined
  onOpenItem?: (itemSlug: string) => void
  onFocusAgent?: (agentId: string) => void
  onOpenDoc?: (docId: string) => void
  /** the canonical mail route — the SAME `MailLinkFn` the desks get, not a
   *  narrowed copy, so a view cannot open mail by a shape the host does not
   *  actually accept */
  onOpenMail?: MailLinkFn
  /** The active hire draft, projected into the Attention desk when Canvas is hidden. */
  attentionDraft: DraftNodeProps | null
  /** the canonical desk's own host routes, to pass straight through to a
   *  `DeskSlot`. The view supplies no stubs and invents no handler. */
  deskExtras: Partial<DeskChatProps>
  /** a project's desk, the one its pinned window draws (Attention desk panel) */
  projectDesk: (node: CanvasNode) => ReactNode
}

export interface OrgCanvasProps {
  tree: TreePayload
  op: OpFn
  slug: string
  toast: ToastFn
  mailEvt: MailEvent | null
  /** Render a view as a SIBLING of the canvas viewport, inside this host's own
   *  providers — the desk registry, the killswitch and the surface routes.
   *
   *  ⚠ WHY A SLOT RATHER THAN A SECOND HOST. The Attention view mounts a
   *  canonical desk, and a desk must register in the ONE registry or two live
   *  composers become possible. It is a sibling of `.viewport` rather than a
   *  child so it escapes the pan/zoom transform, and so hiding its own stage
   *  can never hide the pin layer — which `adoptPinLayer` appends INSIDE the
   *  viewport. */
  renderOrgSlot?: (ctx: OrgSlotContext) => ReactNode
  /** Whether the canvas world is the presented view. The SHELL sets this — it
   *  owns the view toggle, so it is the only place that knows — and THIS
   *  component does the hiding, because it is the only place that knows which
   *  of its children are world and which is the adopted pin layer.
   *
   *  ⚠ THE SHELL MUST NOT HIDE OR UNMOUNT THE CANVAS ITSELF. `display: none`
   *  on `.viewport` takes every pinned window with it. `'hidden'` here keeps
   *  the viewport and the pin layer untouched and puts the world away by
   *  inherited visibility, which also PRESERVES LAYOUT: the camera, the
   *  springs and `posOf` survive the switch. */
  canvasContent?: 'shown' | 'hidden'
  activeAgentsOnly?: boolean
  onActiveAgentsOnly?: (value: boolean) => void
  /** App settings > Org mailbox: what dragging an agent onto the org mailbox does (absent: make it the holder) */
  inboxDragMode?: InboxDragMode
  /** filled with the Agents List on screen (its map and rows, in its
   *  order, for a filter) — Quick chat's superior picker reads it (App owns
   *  the ref) */
  agentList?: { current: AgentListSource | null }
  /** Main-window function-key routes to this canvas's existing camera actions. */
  canvasShortcuts?: CanvasShortcutRef
  /** open the user's inbox, optionally jumped to a specific mail id */
  onInbox?: (jump?: string, keepOpen?: boolean) => void
  /** Open the current org's global docket and full presentations gallery. */
  onDocket?: (keepOpen?: boolean) => void
  onPresentations?: (keepOpen?: boolean) => void
  /** open the work docket at ONE item — a tool chip's docket link */
  onWorkItem?: (slug: string) => void
  /** D-199: open the accounts panel — the route out of the no-harness state,
   *  which the canvas can reach but cannot render itself (it lives in App). */
  onAccounts?: () => void
  /** open GENERAL org settings (user ruling 2026-09-11): the eye's ⚙ and its
   *  context menu both go here. Same shape as `onAccounts` and for the same
   *  reason — SettingsPanel lives in App, not on the canvas. When absent, the
   *  controls disappear rather than becoming dead. */
  onOrgSettings?: (keepOpen?: boolean) => void
  /** App menu › Modes › Attract mode is on (attract/attract.ts); the cycle
   *  starts here after five minutes without input */
  attract?: boolean
  /** attract mode opening the inbox or docket at one row, or closing what it
   *  opened (null): App owns both panels */
  onAttractPanel?: (panel: AttractPanel, via?: ReleaseVia) => void
  /** the docket as attract sees it (attract/panels.ts): open and not attract's, and how to take it back */
  attractDocket?: { foreignSince: () => number | null; closeAll: () => void }
  /** focus an agent's desk on the canvas (camera centerOn / mobile sheet) */
  focusAgent?: string | null
  /** Taskbar question/mention: raise an existing desk before Attention selection. */
  focusAgentDesk?: boolean
  onFocusAgentHandled?: () => void
  /** open one message, from a panel that owns no mailbox — the docket's
   *  `@mail:` references. The three boxes live on THIS side and the router
   *  below already knows which is which, so the shell hands the pointer down
   *  rather than growing a second copy of that routing table. Consumed once,
   *  exactly like `focusAgent`. */
  openMailAt?: { id: string; to: string; seq?: number } | null
  onOpenMailHandled?: () => void
  /** open one presented document, from a panel that owns no reader — the
   *  same one-shot route as `openMailAt`. The reader here IS the exact GET,
   *  so an id this org does not have is reported by the reader rather than
   *  guessed at up front. */
  openDocAt?: string | null
  onOpenDocHandled?: () => void
  /** open one watchdog's window, from a panel outside the canvas (an Apps
   *  window's Connections row) — the same one-shot route as `openDocAt`. An id
   *  outside the tree's preview still opens: the window reads that exact dog. */
  openDogAt?: string | null
  onOpenDogHandled?: () => void
}

/** has this spring arrived? Both the spring loop (which snaps to the target on
 *  the frame this first holds) and the №25 follow ask it, and they have to ask
 *  the SAME question: the follow may only engage on a node that has come to
 *  rest, so a threshold that drifted between the two would let it engage on a
 *  node the loop still considers in flight — which is the freeze it exists to
 *  avoid. */
// the backdrop grid's pan rate relative to the foreground's — kept close to 1
// so the effect stays a tiny "farther away" cue, not a distinct layer racing
// past the cards.
// (PARALLAX_BG itself moved to canvasbackground.tsx with that layer.)
// Until the viewport has a size, keep a small initial preview instead of
// mounting the whole org only to cull it on the next render.
const UNMEASURED_CARD_LIMIT = 32

const atRest = (s: Spring, tgt: Pt): boolean =>
  Math.abs(tgt.x - s.x) <= 0.4 && Math.abs(tgt.y - s.y) <= 0.4
  && Math.abs(s.vx) <= 2 && Math.abs(s.vy) <= 2

/** Move browser-owned state whose key includes a node id. The server's rename
 * is authoritative; this only carries the corresponding client view state
 * across the same validated identity transition. Existing destination values
 * win defensively, so a stale or hand-edited key is never overwritten. */
const migrateClientNodeState = (slug: string, from: string, to: string): void => {
  try {
    const oldDraft = `orgtree-draft-${slug}-${from}`
    const newDraft = `orgtree-draft-${slug}-${to}`
    const draft = localStorage.getItem(oldDraft)
    if (draft != null) {
      if (localStorage.getItem(newDraft) == null) localStorage.setItem(newDraft, draft)
      localStorage.removeItem(oldDraft)
    }
    for (const suffix of ['eyemin', 'eyeseen']) {
      const key = `orgtree-${suffix}-${slug}`
      const raw = localStorage.getItem(key)
      if (!raw) continue
      const ids = JSON.parse(raw) as unknown
      if (!Array.isArray(ids)) continue
      const next = [...new Set(ids.map((id) => id === from ? to : id))]
      if (JSON.stringify(next) !== JSON.stringify(ids)) localStorage.setItem(key, JSON.stringify(next))
    }
    const pileKey = `orgtree-pile-${slug}`
    const rawPile = localStorage.getItem(pileKey)
    if (rawPile) {
      const pile = JSON.parse(rawPile) as unknown
      if (pile && typeof pile === 'object' && !Array.isArray(pile)) {
        const next: Record<string, string> = {}
        for (const [parent, front] of Object.entries(pile as Record<string, unknown>)) {
          const nextParent = parent === from || parent.startsWith(`${from}|`)
            ? to + parent.slice(from.length) : parent
          next[nextParent] = front === from ? to : String(front)
        }
        if (JSON.stringify(next) !== JSON.stringify(pile)) localStorage.setItem(pileKey, JSON.stringify(next))
      }
    }
  } catch { /* private mode or hand-edited state — never block tree updates */ }
}

// Switching organizations restores each org's OWN saved camera (user spec
// 2026-09-10: selecting an org from the tray list or the sidebar reopens its
// saved pins, popouts and canvas position — pins and popouts already restore
// per org; the camera is this pair's job). Only the FIRST canvas a session
// shows keeps the configured start-view intro (org glide / switchboard /
// remember): a later switch is a return to a place the user already
// arranged, so it restores like 'remember' does. Module-level on purpose —
// an org switch unmounts the canvas, so the fact "this session already
// showed a canvas" must live outside the component; a page reload starts a
// fresh session and plays the configured intro again.
let firstCanvasSlug: string | null = null
let leftFirstOrg = false

/** THE CAMERA INTENT - the view a command asked for, which the canvas keeps
 *  honouring as the available canvas changes under it (user 2026-09-11).
 *    'org'    the whole-org fit - the historical `fitFollowing` boolean.
 *    'focus'  one target filling the canvas: an agent's desk, or the
 *             SWITCHBOARD when the id is the eye.
 *  DIFFERENT GEOMETRY TRIGGERS: 'org' refits when the org's extent OR the
 *  canvas changes; 'focus' only when the canvas does (a desk's size is
 *  fixed). RELEASED by `animateTo` - so any unclaimed camera move, a manual
 *  pan or a wheel zoom drops it - and REPLACED, never stacked, by the next
 *  command. */
type CamIntent =
  | { kind: 'org' }
  | { kind: 'focus'; id: string; z: number | null; onCanvas?: boolean }
/** A draft temporarily owns the camera; cancellation restores its prior intent,
 *  including whole-org fit and manually positioned views, not only desks. */
interface DraftOrigin {
  view: View
  intent: CamIntent | null
  desk: DraftDeskFocus | null
  target: { id: string; generation: number | undefined } | null
}
/** tests only: put the module back in the fresh-session state */
export const resetCanvasSessionForTests = (): void => { firstCanvasSlug = null; leftFirstOrg = false }

export { pruneRetiredView } from './canvaslayout'

/**
 * The Agents List's context-menu host (user request 2026-09-12).
 *
 * ⚠ IT IS A COMPONENT, AND IT IS MOUNTED INSIDE THE LIST'S FRAME, for two
 * reasons that are the same reason: `useContextMenu` and `ConfirmModal` both
 * resolve the document they render into from the SURFACE they are called in
 * (popout.tsx), and the Agents List pops out into a window of its own. Called
 * from OrgCanvas's body they would resolve to the main window and put the menu
 * — and the retire dialog behind it — in the wrong one.
 *
 * The rows stay where they are, rendered by the canvas, because they are built
 * from the canvas's own handlers; this only lends them the menu handle and the
 * confirm. The shared menu records its row anchor so the list's click-away
 * rule recognizes a press in its own menu even though it lives in the body.
 */
function AgentListMenuHost({ render, map, op, slug, toast }: {
  render: (menu: ContextMenuHandle,
    ask: (a: { id: string; kind: RetireKind }) => void,
    deskNow: ReturnType<typeof useDeskActionsNow>) => ReactNode
  map: Map<string, CanvasNode>
  op: OpFn
  /** for the desk registry: the popout entries read it when the menu opens */
  slug: string
  toast: ToastFn
}) {
  const menu = useContextMenu()
  // ⚠ HERE AND NOT IN OrgCanvas's BODY: the desk registry's context provider is
  // `<DeskHosts>`, which OrgCanvas RENDERS — a hook called in its body would
  // read the context from outside the provider and get null. This host is
  // inside it, with the rows.
  const deskNow = useDeskActionsNow(slug)
  const [asking, setAsking] = useState<{ id: string; kind: RetireKind } | null>(null)
  const body = useSurfaceDocument().body
  const node = asking ? map.get(asking.id) : null
  return <>
    {render(menu, setAsking, deskNow)}
    {menu.node}
    {/* the confirm is the CARD's confirm — same wording, same op, same undo
        toast (canvas/agentmenu.tsx). It is portaled out of the list's own
        scroller, which clips, into whichever document this list is in. */}
    {node && asking && createPortal(
      <AgentRetireConfirm kind={asking.kind} node={node} op={op} toast={toast}
        close={() => setAsking(null)} />, body)}
  </>
}

/** THE ONE PLACE THE CANONICAL AGENT MENU IS BUILT FOR SOMEBODY ELSE'S
 *  SURFACE (user scope expansion 2026-09-19). Every navigation target marked
 *  with `data-agent-nav` — an agent name that jumps, a desk edge chip, a pile
 *  row, a pinned placeholder, a ref chip in prose, the mail sender chip in
 *  App.tsx, which is not even a descendant of this canvas — reaches this
 *  builder through `agentnav.tsx`'s registry. None of them carries its own
 *  entry list, its own labels, its own gating or its own confirm.
 *
 *  ⚠ IT IS `trayRowMenu`, NOT A SECOND BUILDER. The Agents List row already
 *  had a menu for an ARBITRARY node built from the canvas's own handlers, so
 *  the expansion needed a way to REACH it, not another copy of it.
 *
 *  ⚠ INSIDE `<DeskHosts>` FOR THE SAME REASON THE TRAY'S MENU HOST IS: the
 *  desk registry's provider is DeskHosts, and `useDeskActionsNow` called in
 *  OrgCanvas's own body would read the context from outside it and get null,
 *  silently dropping the popout and show-window entries.
 *
 *  An unknown id yields NO entries rather than a stub menu — the same rule
 *  agentmenu.tsx applies to a handler a surface cannot offer. The target then
 *  keeps the copy-only menu it has today, which is the honest answer for a
 *  name this tree does not hold.
 *
 *  ⚠ THAT LAST SENTENCE WAS FALSE FOR ONE SHAPE until 2026-09-20, and it is
 *  a comment worth not trusting on its word. A marked target with NO copy
 *  object above it offered nothing at all — not even `Copy agent name` —
 *  because `open` built the copy entry only when the builder had answered.
 *  `contextmenu.tsx` now hoists that entry out of the guard, so both arms are
 *  structurally parallel and this paragraph is true for every shape;
 *  agentnavmenu.test.tsx §12/§12.1 hold the two arms to the same answer. */
export function agentTooltipInfo(n: CanvasNode | undefined,
  providers: ProviderInfo[] = [], accounts?: AccountRegistryPayload | null,
  defaultEffort?: string, effortLevels?: readonly string[],
  projectTree?: Pick<TreePayload, 'slot_leases' | 'watchdogs'>, live?: ListenerLive): AgentTooltipInfo | null {
  if (!n || n.state === 'user') return null
  if (n.kind === 'project' || n.tier === 'project') {
    // Same helpers and feed as the header badges. The shared native-title
    // host adds a name line only for identity-less links (USER 11:17:42Z).
    const { texts } = projectHeaderFacts(n, projectTree, live)
    // USER 2026-10-21 15:59:29Z: the chip content itself, nothing extra.
    return { title: texts.length ? texts.join(' · ') : n.id }
  }
  const draftTier = n.state === 'draft' && !!n.tier
  const provider = n.tier ? providerOf(n.tier) : null
  const retired = n.state !== 'live' && n.state !== 'draft'
  const providerInfo = provider ? providers.find(p => p.id === provider) : undefined
  const catalogTier = providerInfo?.tiers?.find(t => t.tier === n.tier)
  const version = n.scope?.model_version
  const catalogName = version
    ? catalogTier?.display_versions?.[version] || n.model_id
    : catalogTier?.display_name || catalogTier?.name || catalogTier?.label || n.model_id
  const model = provider === 'openrouter'
    ? `OpenRouter ${catalogTier?.name || catalogTier?.label || n.model_id || ''}`.trim()
    : provider === 'langserver'
      ? `${catalogTier?.server || (catalogTier?.name?.includes(' · ')
        ? catalogTier.name.split(' · ').at(-1) : undefined) || 'llama.cpp'} ${catalogTier?.label || catalogName || ''}`.trim()
      : catalogName && provider === 'google' && /^(claude|gpt)-/.test(n.model_id || '')
        ? `${catalogName} (Antigravity)` : catalogName
  // `defaultEffort` is empty for an agent that takes only its own level (`ownEffort`)
  const effort = effortLevels?.length === 0 ? undefined : draftTier ? '(not started)'
    : [n.effort_effective, n.scope?.effort, defaultEffort]
      .find(value => typeof value === 'string' && EFFORT_LEVELS.includes(value))
  const accountRows = accounts?.accounts?.filter(row => row.provider === provider) ?? []
  const hasDefault = (provider !== 'openrouter' && provider !== 'langserver'
    && !!providerInfo?.status?.installed) || accountRows.some(row => row.ambient)
  const accountCount = accountRows.filter(row => !row.ambient).length + (hasDefault ? 1 : 0)
  // the default account says what it is: "default" alone read as a setting (USER 2026-11-24 m7270f18789ba)
  const accountName = n.account_label?.trim() || n.account || 'default'
  const account = accountCount > 1
    ? accountName === 'default' ? 'default account' : accountName
    : undefined
  const fast = n.scope?.fast_mode && fastModeSupported(n.tier, version, catalogTier) ? 'fast' : undefined
  const values = [model ? model + (retired ? ' (retired)' : '') : undefined, n.model_version_note, effort, account, fast]
    .filter((value): value is string => !!value?.trim())
  return values.length ? { title: values.join(' · ') } : null
}

function AgentNavHost({ map, op, slug, toast, goTo, build, providers, accounts, defaultEffort, tree }: {
  map: Map<string, CanvasNode>
  op: OpFn
  slug: string
  toast: ToastFn
  goTo: (id: string) => void
  providers: ProviderInfo[]
  accounts?: AccountRegistryPayload | null
  defaultEffort?: string
  tree: TreePayload
  build: (n: CanvasNode, go: () => void,
    ask: (a: { id: string; kind: RetireKind }) => void,
    deskNow: ReturnType<typeof useDeskActionsNow>, target?: Element) => MenuEntry[]
}) {
  const deskNow = useDeskActionsNow(slug)
  const [asking, setAsking] = useState<{ id: string; kind: RetireKind } | null>(null)
  const body = useSurfaceDocument().body
  const node = asking ? map.get(asking.id) : null
  // registered during render, and read only when a menu opens: a memo'd row
  // that never re-renders must still raise today's menu (agentnav.tsx)
  useProvideAgentNav((id: string, target?: Element) => {
    const n = map.get(id)
    return n ? build(n, () => goTo(id), setAsking, deskNow, target) : []
  }, (id: string): AgentTooltipInfo | null => agentTooltipInfo(
    map.get(id), providers, accounts,
    ownEffort(slug, map.get(id)?.tier, seatHarness(map.get(id))) ? '' : defaultEffort,
    MUSE_TIERS.includes(map.get(id)?.tier ?? '')
      ? museEffortLevels(map.get(id)?.tier ?? '', map.get(id)?.scope?.model_version ?? null,
        map.get(id)?.account ?? null)
      : seatEffortLevels(slug, map.get(id)?.tier, map.get(id)?.scope?.model_version ?? null, seatHarness(map.get(id))), tree, listenersLive(map)),
  // a plain click on an agent link: its chat, when it has an audience with the user
  (id: string) => { const n = map.get(id); return !!n && agentLinkChat(slug, n) })
  // the CARD's confirm — same wording, same op, same undo toast — portaled
  // into this document, exactly as the tray's menu host does it
  return node && asking
    ? createPortal(<AgentRetireConfirm kind={asking.kind} node={node} op={op}
        toast={toast} close={() => setAsking(null)} />, body)
    : null
}

/** How long a CONFIRMED hand move may keep overriding the tree while the
 *  read that carries it is still on its way. */
const PENDING_MOVE_MS = 5000
/** one shown-but-unconfirmed hand move; `settled` once its op succeeded */
type PendingMove = { to: string | null; settled: boolean }

// the nav cluster's two camera buttons, named ONCE: the button tooltip and the
// empty-canvas menu entry read the same words, so the two cannot drift apart
export const HUD_FIT = 'fit the whole org'
/** two still middle clicks this close in time (ms, the Windows default double-click time) and space (px) fit the org */
export const DOUBLE_MIDDLE_MS = 500
export const DOUBLE_MIDDLE_PX = 6
export const HUD_SWITCHBOARD = 'jump to the switchboard'
const sentence = (s: string) => s.charAt(0).toUpperCase() + s.slice(1)

/** One watchdog's detail window (FR-18), as many as are open: each loads its
 *  own dog when the tree holds only its metadata (docket
 *  several-instances-of-the-same-modal-team-slots-i). */
function WatchdogInstance({ slug, id, dogs, op, toast, close }: {
  slug: string; id: string; dogs?: Watchdog[]; op: OpFn; toast: ToastFn; close: () => void
}) {
  const detail = useWatchdogDetail(slug, id, dogs ?? [])
  return detail.dog
    ? <MaybePortal><WatchdogPanel slug={slug} toast={toast} op={op} dogs={dogs} dog={detail.dog} close={close} /></MaybePortal>
    : <ModalOverPins><div className="overlay" onClick={close}>
      <div className="settings content-height" role="dialog" aria-label="watchdog" onClick={e => e.stopPropagation()}>
        <p role="status">{detail.error ?? 'Loading watchdog…'}</p><button onClick={close}>close</button>
      </div></div></ModalOverPins>
}

/** A document the tree does not list is fetched first, to learn whose it is;
 *  then it opens in the reader it belongs to (readers.ts). This is what shows
 *  meanwhile, and what says so if it cannot be loaded. */
function DocOpening({ slug, docId, close, onLoaded }: {
  slug: string; docId: string; close: () => void; onLoaded: (doc: LoadedDoc) => void
}) {
  const { doc, err } = useDoc(slug, docId)
  const latest = useRef(onLoaded); latest.current = onLoaded
  // a document that names no agent or project has no reader to open in
  const owner = typeof doc?.node === 'string' && doc.node.length > 0
  useEffect(() => { if (doc && owner) latest.current(doc) }, [doc, owner])
  const problem = err ?? (doc && !owner ? 'it names no agent or project' : null)
  return <PinFrame kind="doc" pinnable={false} title="Presented documents" panel="settings wide gallery-modal" close={close}>
    <div className={problem ? 'ask-warn' : 'dim pad'}>{problem ? `Could not load presentation: ${problem}` : 'Loading presentation…'}</div>
  </PinFrame>
}

/** how long a spark waits for the org mailbox node to appear (first outside mail) */
const BOX_SPARK_HOLD_MS = 10_000

/** ⚠ MEMOIZED (4.8.1 perf fix 2). App re-renders on every app-feed frame (its org list, native
 *  notifications); without `memo` each of those re-rendered this whole canvas and every card in it.
 *  App passes stable props (`useStableFn` handlers, a `useCallback` render prop): an inline closure
 *  added there silently brings that back. */
export const OrgCanvas = memo(OrgCanvasView)

function OrgCanvasView({ tree, op, slug, toast, mailEvt, onInbox, onDocket, onPresentations, onOrgSettings, onWorkItem,
  onAccounts, focusAgent, focusAgentDesk, onFocusAgentHandled, openMailAt,
  onOpenMailHandled, openDocAt, onOpenDocHandled, openDogAt, onOpenDogHandled, canvasShortcuts,
  renderOrgSlot, canvasContent = 'shown', agentList, activeAgentsOnly = false,
  onActiveAgentsOnly, inboxDragMode = 'holder', attract = false, onAttractPanel, attractDocket }: OrgCanvasProps) {
  const worldHidden = canvasContent === 'hidden'
  const worldHiddenRef = useRef(worldHidden)
  worldHiddenRef.current = worldHidden
  // the native side's word on whether this window is on screen, for the one focus path (centerOn)
  useEffect(() => watchMainWindow(), [])
  const [draft, setDraft] = useState<DraftState | null>(null)
  const draftRef = useRef(draft); draftRef.current = draft
  const draftOrgRef = useRef(slug); draftOrgRef.current = slug
  const [pendingProject, setPendingProject] = useState<{ draft: DraftState; slug: string } | null>(null)
  // This object is also the request token. Update the ref synchronously so
  // repeated Enter/click events cannot submit twice before React renders.
  const pendingProjectRef = useRef(pendingProject)
  useEffect(() => {
    pendingProjectRef.current = null
    setPendingProject(null)
    return () => { pendingProjectRef.current = null }
  }, [slug])
  const [draftForm, setDraftForm] = useState<DraftForm | null>(null)
  // a hire on its way (user 2026-10-20 16:45Z): the placeholder stays where it
  // is, greyed, until the new card arrives and takes its exact place. `id` is
  // the response's; `name` is the hired name when no card had it at Hire, so a
  // feed that beats the response is recognised too
  const [pendingHire, setPendingHire] = useState<{ slug: string; id?: string; name?: string; pos: Pt } | null>(null)
  const pendingHireRef = useRef(pendingHire); pendingHireRef.current = pendingHire
  // the pending hires whose card arrived (through the feed, before or after
  // the response): a late response still does its bookkeeping
  const arrivedHires = useRef(new WeakSet<object>())
  // Keep the birth slot until a later layout change, rather than integrating
  // a seed toward a different target during the handoff itself.
  const hirePlacement = useRef<{ id: string; pos: Pt; target?: Pt } | null>(null)
  useEffect(() => {
    pendingHireRef.current = null
    setPendingHire(null)
    hirePlacement.current = null
  }, [slug])
  const draftOrigin = useRef<DraftOrigin | null>(null)
  const draftReturn = useRef<DraftOrigin | null>(null)
  const draftTimer = useRef<ReturnType<typeof setTimeout> | null>(null)
  useEffect(() => () => {
    if (draftTimer.current !== null) clearTimeout(draftTimer.current)
    draftOrigin.current = null
    draftReturn.current = null
  }, [slug])
  // Draft forms are intentionally not restored on reopening. Resume the
  // incomplete tutorial at the real token instead of pointing to a lost form.
  useEffect(() => { if (!draft) firstUseCancel(slug) }, [slug, draft])
  // The agent whose desk is open TEMPORARILY (tempdesk.tsx). Plain local state
  // and nothing else: no pin, no popout, no saved layout row, no change to the
  // focused node — which is what makes "closing puts the view back" true by
  // construction rather than by restoring anything.
  const [tempDeskId, setTempDeskId] = useState<string | null>(null)
  const [lineageId, setLineageId] = useState<string | null>(null)
  const [restoreDesks, setRestoreDesks] = useState(() => savedDeskIdentities(slug))
  useEffect(() => { setRestoreDesks(savedDeskIdentities(slug)) }, [slug])
  const restoredModalOrg = useRef<string | null>(null)
  const [trayOpen, setTrayOpen] = useState(false)   // the flat agent tray
  const trayWrapRef = useRef<HTMLDivElement | null>(null)
  const [trayQ, setTrayQ] = useState('')            // №26: tray name filter
  const [trayArch, setTrayArch] = useState(false)   // archived rows shown (user
                                                    // spec: hidden by default)
  const [oiOpen, setOiOpen] = useState(false)       // the ORG-mailbox viewer
  // inline mail links (user spec 2026-07-31): a chat's send chip opens the
  // box that HOLDS the mail, selected on it — user inbox, a node's inbox, or
  // the org mailbox for outbound. Jump ids clear when the modal closes.
  // the REQUEST, not the target: two clicks on the same message are two
  // requests, and the panel's latch compares the request (`jumpKey`).
  // `agent` is the mailbox it is for: each agent's Mail is its own window.
  const [nodeInboxJump, setNodeInboxJump] =
    useState<{ agent: string; id: string; seq: number } | null>(null)
  // the folder a project's mailbox window is asked to open on (its node's queue
  // badge, as its desk's queue card does): a request, cleared when the window closes
  const [nodeInboxFolder, setNodeInboxFolder] =
    useState<{ agent: string; folder: string; seq: number } | null>(null)
  // the org-mail a link or a reference targets — a REQUEST, so a repeat
  // click on the same row is a second request (`jumpKey`)
  const [oiJump, setOiJump] = useState<{ id: string; seq: number } | null>(null)
  // "Open in org mailbox" on a Hub contact link: the panel's view of one
  // address, also a REQUEST. A jump and an address view replace each other.
  const [oiParty, setOiParty] = useState<{ address: string; seq: number } | null>(null)
  // the org mailbox window at ONE hub thread (4.9.0): a thread chip, a `@thread:` reference, any thread link
  const [oiThread, setOiThread] = useState<{ peer: string; name: string; seq: number } | null>(null)
  // the "N threads" chip opens the org mailbox window on its Threads tab (review 2026-12-04, OT-14)
  const [oiThreadsTab, setOiThreadsTab] = useState(0)
  // the org mailbox AT one feed (Mail hub feeds, 4.14.0): a feed mention's click without Hubchat (design 6.1)
  const [oiFeed, setOiFeed] = useState<{ hub: string; slug: string; seq: number } | null>(null)
  // ...or on the Feeds tab (the "N feeds" chip under the tile): each click is a request
  const [oiFeedsTab, setOiFeedsTab] = useState(0)
  // ...with this agent chosen as the binder of the thread about to be made (the tile's "Open a thread…")
  const [oiNewBinder, setOiNewBinder] = useState<string | null>(null)
  // the lineage panel is not rendered in Orgtree 4 (ledger B1), so its one
  // id stays the single-target toggle it always was
  const toggleLineage = useCallback((id: string, keepOpen = false) => {
    toggleNodePanel('lineage', lineageId, id, setLineageId, slug, keepOpen)
  }, [lineageId, slug])

  // ---- mobile wave (D-123/D-125) ----
  // the desk SHEET: explicit state, mobile-only. This deliberately does NOT
  // touch focusId — at compact the zoom clamps below Z_DESK so the camera-
  // derived focus never fires, and the two sources of truth never coexist
  // (the spec's §2-① haunting dissolves by partition, not by a third guard).
  const [sheetId, setSheetId] = useState<string | null>(null)
  const [sheetDogs, setSheetDogs] = useState(false)   // header dog list open
  const [hireOpen, setHireOpen] = useState(false)     // compact hire form
  const [, setVpTick] = useState(0)                   // re-render on resize

  useEffect(() => {
    if (!trayOpen) return
    const closeOnOutsidePointer = (event: PointerEvent) => {
      // A pinned or detached PinFrame is a window, not a centred modal. Its
      // panel may be portalled away from trayWrapRef, so the ordinary tray
      // containment check must not dismiss it from a main-window gesture.
      const detached = restoredWindows(slug).some(r => r.kind === 'agent-list')
      if (isModalPinned('agent-list', slug) || detached) return
      const root = trayWrapRef.current
      if (!root) return
      const path = typeof event.composedPath === 'function'
        ? event.composedPath()
        : []
      if (path.includes(root)) return
      if (event.target instanceof Node && root.contains(event.target)) return
      // Its own menu portals to the body. Keep the list alive through the
      // press that chooses an entry; other surfaces' menus remain outside.
      if (contextMenuBelongsTo(event.target, root)) return
      // Capture observes the gesture but never consumes it: the outside
      // control or canvas still receives the same pointerdown/click/drag.
      setTrayOpen(false)
    }
    const closeOnEscape = (event: KeyboardEvent) => {
      // `defaultPrevented` is the Escape STACK's answer (shared.ts useEsc): the
      // top surface — a row's open context menu — has already taken this key
      // and closed itself. One Escape closes one thing.
      if (event.key === 'Escape' && !event.defaultPrevented) {
        if (isModalPinned('agent-list', slug) || restoredWindows(slug).some(r => r.kind === 'agent-list')) return
        setTrayOpen(false)
      }
    }
    document.addEventListener('pointerdown', closeOnOutsidePointer, true)
    document.addEventListener('keydown', closeOnEscape)
    return () => {
      document.removeEventListener('pointerdown', closeOnOutsidePointer, true)
      document.removeEventListener('keydown', closeOnEscape)
    }
  }, [slug, trayOpen])

  const compact = isCompact()
  const compactRef = useRef(compact); compactRef.current = compact
  // the eye's unread-mail GLOW is gone (user ruling 2026-08-04: only agents
  // that need the user's answer glow; the header ask icon carries the rest).
  // The seen-stamp bookkeeping stays: the inbox count badge still uses it.
  // guarded like every other client-state read in this file: a browser that
  // BLOCKS storage throws from the `localStorage` getter itself, and this one
  // runs during OrgCanvas's FIRST RENDER — unguarded it took the whole app to
  // the crash screen the moment the tree loaded, which is the same startup
  // failure as the crash reporter's (redteam-opus 2026-09-07, seen in Chrome).
  const [, setInboxSeen] = useState(() => {
    try { return localStorage.getItem('orgtree-inbox-seen-' + slug) ?? '' }
    catch { return '' }
  })
  // ⚠ NOT A LITERAL. This used to spell out eleven prices of its own and the
  // copy went stale: `astra` reached ledger.TIERS and shared.ts's codex table
  // but never this line, so a payload without `tiers` priced an astra seat at
  // nothing. `ALL_TIER_SEAT` is the merge of the three family tables, which
  // chiptips §8b holds against the backend — one place to update, one check.
  const seats = tree.tiers ?? ALL_TIER_SEAT
  // FR-15 M8: hire surfaces render from the provider payload — whether the
  // codex family is hireable HERE and NOW (CLI installed + signed in) or
  // still a disabled preview, with the payload's own reason as the tooltip.
  // D-203: a provider switch is a machine-wide mutation. `req()` wakes the
  // livebus after it saves, so this reader refetches immediately and the
  // canvas behind App settings changes before the modal closes. The old
  // fetch-once effect made a correctly persisted toggle look inert until a
  // reload or org change.
  const providerPayload = useAppRead('providers', getProviders)
  const accountPayload = useAppRead('accounts', getAccountRegistry)
  const orgHireProviders = useOrgHireProviders(slug)
  // a signed-in registered account makes Claude and Codex hirable (`providersWithAccounts`)
  const providerEntries = useMemo(() => providersWithAccounts(providerPayload?.providers ?? [], accountPayload?.accounts),
    [providerPayload, accountPayload])
  const codexProvider = providerEntries.find(
    (v) => v.id === 'openai') ?? null
  const antigravityProvider = providerEntries.find(
    (v) => v.id === 'google') ?? null
  // the OpenRouter lane (2026-09-02): its entry ALSO carries the runtime
  // tiers (the user's favorites) that every hire surface draws from the
  // shared registry — adopted here, on the canvas's own poll, so the chips
  // and the generated tier CSS follow the settings panel within one poll
  useEffect(() => { setCatalogTiers(providerPayload?.catalog) },
    [providerPayload?.catalog])
  const openrouterProvider = providerEntries.find(
    (v) => v.id === 'openrouter') ?? null
  useEffect(() => { setOpenRouterTiers(openrouterProvider?.tiers) },
    [openrouterProvider])
  // the Language model server lane: the models offered on the user's own servers
  // are runtime tiers too, adopted the same way
  const langserverProvider = providerEntries.find(
    (v) => v.id === 'langserver') ?? null
  useEffect(() => { setLangServerTiers(langserverProvider?.tiers) },
    [langserverProvider])
  // the conditional Antigravity tiers (Argon, Krypton, Neon and Carbon) the same poll says agy lists —
  // for the surfaces that carry no HireState of their own
  useEffect(() => { setOfferedConditionalTiers(antigravityProvider?.tiers) },
    [antigravityProvider])
  // the Muse family: every tier conditional on the account's own catalog rows
  const museProvider = providerEntries.find(
    (v) => v.id === 'muse') ?? null
  useEffect(() => { setMuseProvider(museProvider) }, [museProvider])
  const allowMuse = orgHireProviders?.has('muse')
  const allowOpenAI = orgHireProviders?.has('openai')
  const allowGoogle = orgHireProviders?.has('google')
  const allowClaude = orgHireProviders?.has('claude')
  const allowOpenRouter = orgHireProviders?.has('openrouter')
  const allowLangServer = orgHireProviders?.has('langserver')
  const museHire = useMemo(() => hireOf(museProvider, false, allowMuse), [museProvider, allowMuse])
  // …and the org doc's own tier→model table, so a node still running on a
  // favorite that was since deselected is named by its model, not its slug
  useEffect(() => { noteTierModels(tree.models) }, [tree.models])
  // D-199: Claude is read from the payload like the other two. It never was —
  // there was no `claudeProvider` at all, which is why a machine with only
  // Codex set up still offered four live Claude hire buttons.
  const claudeProvider = providerEntries.find(
    (v) => v.id === 'claude') ?? null
  // the conditional Claude tier (Mythos) the same poll says a signed-in Claude login provides, for the
  // surfaces that carry no HireState of their own
  useEffect(() => { setOfferedClaudeTiers(claudeProvider?.tiers) },
    [claudeProvider])
  // `installed` rides along because the offer rule needs to tell "absent" from
  // "signed out" — hiding is reserved for the first (see `familyOffer`).
  // D-202 moved `hireOf` into shared.ts when the accounts panel and the two
  // dropdown surfaces started asking the same question.
  const absenceKnown = providerPayload?.checking === false
  const codexHire = useMemo(() => hireOf(codexProvider, absenceKnown, allowOpenAI), [codexProvider, absenceKnown, allowOpenAI])
  const antigravityHire = useMemo(() => hireOf(antigravityProvider, absenceKnown, allowGoogle), [antigravityProvider, absenceKnown, allowGoogle])
  const claudeHire = useMemo(() => hireOf(claudeProvider, absenceKnown, allowClaude), [claudeProvider, absenceKnown, allowClaude])
  const openrouterHire = useMemo(() => hireOf(openrouterProvider, false, allowOpenRouter), [openrouterProvider, allowOpenRouter])
  const langserverHire = useMemo(() => hireOf(langserverProvider, false, allowLangServer), [langserverProvider, allowLangServer])
  const projectHire = useMemo<HireProviders>(() => ({
    claudeHire, codexHire, antigravityHire, openrouterHire, langserverHire, museHire,
  }), [claudeHire, codexHire, antigravityHire, openrouterHire, langserverHire, museHire])
  // D-202: which families exist on this machine at all, for the surfaces that
  // are not hire strips (the model-switch dropdown, the lineage rehire
  // dropdown). Same verdict the chips use — see `providerShown`.
  const presence = presenceOfHires({
    claudeHire, codexHire, antigravityHire, openrouterHire, langserverHire, museHire,
  })
  const userDisabled = useMemo(() => ({
    claude: claudeProvider?.user_enabled === false,
    openai: codexProvider?.user_enabled === false,
    google: antigravityProvider?.user_enabled === false,
    openrouter: openrouterProvider?.user_enabled === false,
    langserver: langserverProvider?.user_enabled === false,
    muse: museProvider?.user_enabled === false,
  }), [claudeProvider, codexProvider, antigravityProvider, openrouterProvider, langserverProvider, museProvider])
  // canonical retired-stack slot (user note 2026-08-06): display-order every
  // parent's children so archived siblings sit CONTIGUOUSLY at the first
  // archived ordinal. Buried members take no layout space, so with a
  // contiguous block the pile's front renders between the same visible
  // neighbors no matter which member fronts it — switching fronts can no
  // longer make the stack jump columns. Pure display transform: the doc's
  // child order is untouched (a drag commits the block order for real).
  // hand re-parents shown before the server confirms them (see PendingMoves).
  // An entry leaves when the op is refused (the card glides back), or once the
  // op has SUCCEEDED and either the tree agrees or a few seconds pass — so a
  // move some later change overrode can never pin a stale layout. Before the
  // op answers, a tree that happens to agree clears nothing: it can be a read
  // taken before an earlier move landed (review-astra n2 — after Undo, that
  // read agreed with the Undo, cleared it, and the next read flashed the card
  // back to the undone parent). Entries are compared by identity, so a
  // replaced entry (the Undo's) is never cleared on behalf of the old one.
  const [pendingMoves, setPendingMoves] = useState<ReadonlyMap<string, PendingMove>>(() => new Map())
  useEffect(() => { setPendingMoves(new Map()) }, [slug])
  const treeRef = useRef(tree); treeRef.current = tree
  const dropPendingMove = useCallback((id: string, entry: PendingMove) => {
    setPendingMoves((m) => {
      if (m.get(id) !== entry) return m
      const next = new Map(m); next.delete(id); return next
    })
  }, [])
  const settlePendingMove = useCallback((id: string, entry: PendingMove) => {
    if (treeParents(treeRef.current).get(id) === entry.to) { dropPendingMove(id, entry); return }
    setPendingMoves((m) => {
      if (m.get(id) !== entry) return m
      return new Map(m).set(id, Object.assign(entry, { settled: true }))
    })
    setTimeout(() => dropPendingMove(id, entry), PENDING_MOVE_MS)
  }, [dropPendingMove])
  useEffect(() => {
    if (!pendingMoves.size) return
    const real = treeParents(tree)
    const done = [...pendingMoves].filter(([id, e]) =>
      e.settled && (!real.has(id) || real.get(id) === e.to))
    if (done.length) setPendingMoves((m) => {
      const next = new Map(m)
      for (const [id, e] of done) if (next.get(id) === e) next.delete(id)
      return next
    })
  }, [tree])   // eslint-disable-line react-hooks/exhaustive-deps
  const pendingTargets = useMemo(
    () => new Map([...pendingMoves].map(([id, e]) => [id, e.to] as const)), [pendingMoves])
  // Sibling drags use a separate endpoint, but must feed the same layout and
  // springs immediately. Like reparenting, only an answered operation can be
  // retired by an agreeing read; an old response/timer cannot retire its Undo.
  const [pendingOrders, setPendingOrders] = useState<ReadonlyMap<string, PendingOrder>>(() => new Map())
  useEffect(() => { setPendingOrders(new Map()) }, [slug])
  const dropPendingOrder = useCallback((id: string, entry: PendingOrder) => {
    setPendingOrders(m => {
      if (m.get(id) !== entry) return m
      const next = new Map(m); next.delete(id); return next
    })
  }, [])
  const settlePendingOrder = useCallback((id: string, entry: PendingOrder) => {
    if (withPendingOrder(treeRef.current, entry) === treeRef.current) {
      dropPendingOrder(id, entry); return
    }
    setPendingOrders(m => m.get(id) !== entry ? m
      : new Map(m).set(id, Object.assign(entry, { settled: true })))
    setTimeout(() => dropPendingOrder(id, entry), PENDING_MOVE_MS)
  }, [dropPendingOrder])
  useEffect(() => {
    for (const [id, entry] of pendingOrders)
      if (entry.settled && withPendingOrder(tree, entry) === tree) dropPendingOrder(id, entry)
  }, [tree]) // eslint-disable-line react-hooks/exhaustive-deps
  const [pendingBunch, setPendingBunch] = useState<(BunchRotation & { settled: boolean }) | null>(null)
  const bunchTimer = useRef<ReturnType<typeof setTimeout> | null>(null)
  useEffect(() => {
    setPendingBunch(null)
    return () => { if (bunchTimer.current !== null) clearTimeout(bunchTimer.current) }
  }, [slug])
  useEffect(() => {
    if (pendingBunch?.settled && withProjectBunchRotation(tree, pendingBunch) === tree) setPendingBunch(null)
  }, [tree, pendingBunch])
  const shownTree = useMemo(() => {
    let shown = pendingBunch ? withProjectBunchRotation(tree, pendingBunch) : tree
    shown = withPendingMoves(shown, pendingTargets)
    for (const entry of pendingOrders.values()) shown = withPendingOrder(shown, entry)
    return shown
  }, [tree, pendingTargets, pendingOrders, pendingBunch])
  const hireId = pendingHire?.id ?? pendingHire?.name
  const hireArrived = !!hireId && (() => {
    const has = (nodes: TreeNode[]): boolean => nodes.some(n => n.id === hireId || has(n.children))
    return has(shownTree.roots)
  })()
  const newHirePosition = useNewHirePosition()
  const vrootFull = useMemo(() => canonPiles(withDraftTree(shownTree, hireArrived ? null : draft, newHirePosition)),
    [shownTree, draft, hireArrived, newHirePosition])   // eslint-disable-line react-hooks/exhaustive-deps
  // hide-retired (user resumed 2026-09-10 13:25): a DISPLAY prune of the
  // LAYOUT tree only. `map` stays FULL below, so desks, mail routing, the
  // agents tray's archived rows, lineage and window restoration keep every
  // retiree addressable — a hidden retiree simply has no canvas position
  // until something reveals it. Reveals are per-session (state, reset on an
  // org switch), and three things reveal: the retired-list token, the
  // switchboard's archived rows, and ANY jump to the retiree (centerOn).
  // ⚠ never prune an archived node that still has a LIVE descendant (a
  // transiently un-reassigned subtree) — hiding it would hide live agents —
  // and never prune a knowledge BEARER: its floating card over the successor
  // is an active consultation surface, not a resting retiree.
  const hideRetired = useHideRetired()
  const [shownRetired, setShownRetired] = useState<ReadonlySet<string>>(() => new Set<string>())
  useEffect(() => { setShownRetired(new Set<string>()) }, [slug])
  const prunedView = useMemo(() => pruneRetiredView(vrootFull, hideRetired, shownRetired),
    [vrootFull, hideRetired, shownRetired])
  // subtree fold (liaison spec 2026-11-01): the reader's folded subtrees,
  // the second DISPLAY prune in the chain (subtreefold.ts). The attention
  // rollup reads the same two signals the card's own asking aura reads, so
  // a member's glow cannot disagree folded vs shown; the ask/mention
  // versions are deps so answering or seeing clears the summary at once, as
  // it clears the card. Attention alone NEVER unfolds (centerOn's explicit
  // jump is the only reveal).
  const collapsedSubtrees = useCollapsedSubtrees(slug)
  const askVersion = useSubmittedAsks()
  const mentionVersion = useSeenMentions()
  const collapsedView = useMemo(() => pruneCollapsedView(prunedView.root, collapsedSubtrees,
    (n) => (!!n.ask && (n.ask.status === 'open' || n.ask.status === 'pending')
        && !askHidden(slug, n.ask.id))
      || (n.state === 'live' && hasUnseenUserMention(n, slug))),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [prunedView, collapsedSubtrees, slug, askVersion, mentionVersion])
  const foldInfo = useMemo(() => subtreeFoldInfo(prunedView.root, collapsedSubtrees,
    collapsedView.summaries), [prunedView, collapsedSubtrees, collapsedView])
  const vroot = collapsedView.root
  const prunedRef = useRef(prunedView.prunedIds)
  useEffect(() => { prunedRef.current = prunedView.prunedIds }, [prunedView])
  const collapsedPrunedRef = useRef(collapsedView.prunedIds)
  useEffect(() => { collapsedPrunedRef.current = collapsedView.prunedIds }, [collapsedView])
  // the retired-list token's open menu: the parent id whose list is showing
  const [retiredOpen, setRetiredOpen] = useState<string | null>(null)
  const map = useMemo(() => flatten(vrootFull, seats), [vrootFull])   // eslint-disable-line
  // one toggle for every card's chevron. Folding over an OPEN hire draft is
  // refused, not destructive: the draft card lives inside the subtree, and
  // pruning it would strand the form mid-hire (its state would survive, its
  // surface would not). Expanding is never refused.
  const toggleFold = useCallback((id: string) => {
    if (draft && !getCollapsedSubtrees(slug).has(id)) {
      let cur: string | null | undefined = draft.parent
      while (cur) {
        if (cur === id) {
          toast(['finish or cancel the new agent first — its card is inside this subtree'])
          return
        }
        cur = map.get(cur)?.parent
      }
    }
    toggleCollapsedSubtree(slug, id)
  }, [slug, draft, map, toast])
  const retiredCounts = useMemo(() => {
    const counts = new Map([...prunedView.retiredByParent].map(([id, rows]) => [id, rows.length]))
    if (hideRetired) for (const [id, node] of map) {
      if (node.hidden_retired_children) counts.set(id, (counts.get(id) ?? 0) + node.hidden_retired_children)
    }
    return counts
  }, [map, hideRetired, prunedView])
  const nodeKnowledge = useMemo(() => treePresence(tree, slug, map), [tree, slug, map])
  useEffect(() => {
    noteKnownOrg(slug)
    setOrgMentionCandidates(slug, liveMentionCandidatesFromTree(tree))
    setNetRoster(slug, tree.net)
  }, [slug, tree])
  usePersistedModalOpen('lineage', slug, lineageId !== null, lineageId ? { agent: lineageId, generation: map.get(lineageId)?.generation } : undefined)
  // ---- THE PER-TARGET MODALS, several at once (docket
  // several-instances-of-the-same-modal-team-slots-i, USER 2026-10-20
  // 17:24:20Z: "different versions of the same modal ... should be able to
  // coexist"). Each list holds the targets its kind shows; the opening rules
  // and the durable open markers are canvas/modalinstances.ts. These sit
  // after `map` because each instance's marker carries its generation.
  const agentRestore = (id: string): WindowRestore => ({ agent: id, generation: map.get(id)?.generation })
  const configs = useModalInstances('node-config', slug, agentRestore)
  const inboxes = useModalInstances('node-inbox', slug, agentRestore)
  const teams = useModalInstances('agent-team', slug, agentRestore)
  const slotsPanels = useModalInstances('project-slots', slug, agentRestore)
  const listenersPanels = useModalInstances('project-listeners', slug, agentRestore)
  // the agent docket and its team docket are ONE modal, the Team box
  // unticked or ticked (user 2026-10-18 10:57Z): one instance per target,
  // its scope part of the instance
  const [docketTeam, setDocketTeam] = useState<Readonly<Record<string, boolean>>>({})
  const dockets = useModalInstances('agent-docket', slug,
    (id) => ({ ...agentRestore(id), ...(docketTeam[id] ? { team: true } : {}) }))
  const dogViews = useModalInstances('watchdog', slug, (id) => ({ watchdog: id }))   // FR-18 panels
  // a PROJECT's desk as a modal: "Open desk", or popped out to its own window
  // (point 27, user 2026-10-17 23:28Z, 23:29:47Z); one per project
  const projectDesks = useModalInstances('project-desk', slug, agentRestore)
  const [projectDeskFocus, setProjectDeskFocus] = useState<Readonly<Record<string, number>>>({})
  const hasProjectDesk = projectDesks.has
  const revealProjectDesk = useCallback((id: string) => {
    if (revealOpenPanel(instanceKind('project-desk', id), slug, { agent: id })) return true
    if (!hasProjectDesk(id)) return false
    setProjectDeskFocus(seq => ({ ...seq, [id]: (seq[id] ?? 0) + 1 }))
    return true
  }, [hasProjectDesk, slug])
  const openProjectDesk = (id: string, popout = false) => {
    if (pinnedIdsRef.current.has(id)) {
      if (!popout) { showPin(slug, id, vpSizeNow()); return }
      // An explicit placement action moves the existing project desk; a
      // plain reopening above only reveals it, as on the agent desk.
      removePin(slug, id)
    }
    if (revealExistingDesk(slug, mapRef.current.get(id))) return
    if (revealProjectDesk(id)) {
      if (popout) requestSurfaceAction(instanceKind('project-desk', id), slug, 'popout')
      return
    }
    if (!popout && focusRef.current === id) { centerRef.current?.(id); return }
    // its pin is an agent-pin-layer window (pinAsWindow below), never a
    // modal pin, so there is no modal placement for it to follow
    projectDesks.open(id, { ensureOpen: true, place: false })
    if (popout) requestSurfaceAction(instanceKind('project-desk', id), slug, 'popout')
  }
  // a link into one control of an agent's gear (the desk's cheap-compact
  // warning, "Turn off in settings", when the agent carries its own ON
  // override): opens or raises the panel and hands it the tab and the row
  const [configTarget, setConfigTarget] = useState<{ id: string } & SettingsTarget | null>(null)
  // Same-panel buttons hide pins, including behind another panel (user
  // 2026-10-18 16:42Z); another node's settings open beside them.
  const openConfig = configs.open
  const toggleConfig = useCallback((id: string, keepOpen = false) => {
    openConfig(id, { ensureOpen: keepOpen })
  }, [openConfig])
  // a settings window asked for from another surface (the chats' gear) opens
  // over that surface, in the band dialogs raised from a panel use
  const [configOver, setConfigOver] = useState<ReadonlySet<string>>(() => new Set<string>())
  useSettingsAsk('agent', slug, (ask) => {
    if (!ask.agentId) return
    const asked = ask.agentId
    setConfigOver(old => old.has(asked) === !!ask.over ? old
      : new Set(ask.over ? [...old, asked] : [...old].filter(id => id !== asked)))
    const target = ask.target
    if (target) setConfigTarget((t) => ({ id: ask.agentId!, tab: target.tab, field: target.field, seq: (t?.seq ?? 0) + 1 }))
    toggleConfig(ask.agentId, true)
  })
  const openSlots = slotsPanels.open, openListeners = listenersPanels.open
  const openProjectSlots = useCallback((id: string, place = true) => {
    openSlots(id, { ensureOpen: true, place })
  }, [openSlots])
  // a project's event listeners in their own window (docket
  // slots-tab-header-hold-n-slots-button-with-number, USER 2026-10-20 16:43Z)
  const openProjectListeners = useCallback((id: string, place = true) => {
    openListeners(id, { ensureOpen: true, place })
  }, [openListeners])
  const openDocketInstance = dockets.open
  const openAgentDocket = useCallback((id: string, opts?: { team?: boolean; keepOpen?: boolean; place?: boolean }) => {
    const team = !!opts?.team
    // a switch of scope is an open, never a toggle-closed (as before)
    const sameScope = (docketTeam[id] ?? false) === team
    setDocketTeam(t => (t[id] ?? false) === team ? t : { ...t, [id]: team })
    openDocketInstance(id, { ensureOpen: !!opts?.keepOpen || !sameScope, place: opts?.place })
  }, [docketTeam, openDocketInstance])
  // ---- THE READERS (USER 2026-10-20 19:03:28Z, md184a546b2d7: "one class of
  // reader; one global reader, one agent / project reader per agent or
  // project, one team reader per agent or project team. if a document is
  // already viewable from one, then bring it to the front, otherwise open a
  // new one"). The org's global reader is App's Presented documents; these
  // are the agent / project readers and the team readers, each a gallery in
  // a window of its own. canvas/readers.ts picks which one a document goes to.
  // Opening requests stay separate from the live selection: reporting a
  // deselection must not re-arm the view's default opening selection.
  const [readerDoc, setReaderDoc] = useState<Readonly<Record<string, { id: string; loaded?: LoadedDoc }>>>({})
  const [readerShown, setReaderShown] = useState<Readonly<Record<string, string | null>>>({})
  const readerRestore = (kind: string, id: string): WindowRestore => {
    const own = instanceKind(kind, id)
    const document = Object.hasOwn(readerShown, own) ? readerShown[own] : readerDoc[own]?.id
    return { ...agentRestore(id), ...(document ? { document } : {}) }
  }
  const agentReaders = useModalInstances('agent-gallery', slug, id => readerRestore('agent-gallery', id))
  const teamReaders = useModalInstances('team-gallery', slug, id => ({ ...readerRestore('team-gallery', id), team: true }))
  // THE CANVAS'S FLOATING PANELS (USER 2026-11-25 13:04:54Z m9b2f753b0fa5: an agent link's Focus "should
  // close any floating panels that are open"): every centred per-target window, the lineage, the org
  // mailbox viewer, the desk glance and the retired list. Pinned and popped-out ones stay (closeIfCentred).
  const closeCanvasFloating = () => {
    for (const list of [configs, inboxes, teams, slotsPanels, listenersPanels, dockets, dogViews, projectDesks,
      agentReaders, teamReaders]) list.closeCentred()
    closeIfCentred('lineage', () => setLineageId(null), slug)
    closeIfCentred('org-inbox', () => setOiOpen(false), slug)
    setTempDeskId(null)
    setRetiredOpen(null)
  }
  const closeCanvasFloatingNow = useRef(closeCanvasFloating); closeCanvasFloatingNow.current = closeCanvasFloating
  useEffect(() => onCloseFloating(org => { if (org === slug) closeCanvasFloatingNow.current() }), [slug])
  const noteReaderShown = useCallback((own: string, document: string | null) => setReaderShown(previous =>
    previous[own] === document ? previous : { ...previous, [own]: document }), [])
  const openAgentReader = agentReaders.open, openTeamReader = teamReaders.open
  const agentReaderIds = agentReaders.ids, teamReaderIds = teamReaders.ids
  const closeAgentReader = agentReaders.close, closeTeamReader = teamReaders.close
  /** open (or reveal) `id`'s reader, its team's with `team` */
  const openReader = useCallback((id: string, opts: { team?: boolean; keepOpen?: boolean; place?: boolean;
    document?: string; loaded?: LoadedDoc } = {}) => {
    const kind = opts.team ? 'team-gallery' : 'agent-gallery'
    if (opts.document) {
      const doc = { id: opts.document, ...(opts.loaded ? { loaded: opts.loaded } : {}) }
      setReaderDoc(d => ({ ...d, [instanceKind(kind, id)]: doc }))
    }
    // ONE CLASS OF READER: a centred team reader gives way to a new agent
    // reader as a centred agent reader does, and the other way round
    const [otherKind, otherIds, closeOther] = opts.team
      ? ['agent-gallery', agentReaderIds, closeAgentReader] as const
      : ['team-gallery', teamReaderIds, closeTeamReader] as const
    const placed = otherIds.filter(other => placedInstance(instanceKind(otherKind, other), slug))
    for (const other of otherIds) if (!placed.includes(other)) closeOther(other)
    ;(opts.team ? openTeamReader : openAgentReader)(id, { ensureOpen: opts.keepOpen, place: opts.place,
      siblings: placed.map(other => instanceKind(otherKind, other)) })
  }, [slug, agentReaderIds, teamReaderIds, closeAgentReader, closeTeamReader, openAgentReader, openTeamReader])
  /** THE TEAM BOX IN A READER switches it to the other scope's reader, in its
   *  place: the new reader takes this one's pin (a popped-out one pops out
   *  again), shows the same document, and this one closes. If that reader is
   *  already open, it comes to the front instead. */
  const switchReaderScope = (id: string, team: boolean) => {
    const from = instanceKind(team ? 'agent-gallery' : 'team-gallery', id)
    const to = instanceKind(team ? 'team-gallery' : 'agent-gallery', id)
    const shown = openReaders(slug).find(h => h.scope.kind === (team ? 'agent' : 'team') && h.scope.id === id)?.shown() ?? null
    const pin = readModalPins()[modalPinKey(from, slug)]
    const popped = !!detachedPanel(from, slug)
    ;(team ? closeAgentReader : closeTeamReader)(id)
    if ((team ? teamReaderIds : agentReaderIds).includes(id)) { openReader(id, { team, keepOpen: true }); return }
    if (pin && isModalPinned(from, slug) && !isModalPinned(to, slug)) pinModal(to, pin.rect, slug)
    openReader(id, { team, keepOpen: true, place: false, ...(shown ? { document: shown } : {}) })
    if (popped) requestSurfaceAction(to, slug, 'popout')
  }
  // a document's own node, from the tree's document lists: most openings know
  // it without a fetch
  const docOwner = useMemo(() => {
    const owner = new Map<string, string>()
    for (const n of map.values()) for (const d of n.documents ?? []) if (!owner.has(d.id)) owner.set(d.id, n.id)
    return owner
  }, [map])
  /** the node and its ancestors, nearest first (a team reader shows its
   *  node's and its descendants' documents) */
  const ancestry = useCallback((id: string): string[] => {
    const out: string[] = []
    for (let at: string | null | undefined = id; at && !out.includes(at); at = map.get(at)?.parent) out.push(at)
    return out
  }, [map])
  /** a document whose node is known: an open reader that can show it, in the
   *  fixed order (readers.ts), or its own agent / project reader */
  const routeDocument = useCallback((id: string, node: string | null, loaded?: LoadedDoc): boolean => {
    const reader = pickReader(slug, id, node ? ancestry(node) : [])
    if (reader) { reader.show(id, loaded); return true }
    if (!node) return false
    openReader(node, { keepOpen: true, document: id, loaded })
    return true
  }, [slug, ancestry, openReader])
  // a document whose node the tree does not list: found by its fetch first
  const [docOpening, setDocOpening] = useState<string | null>(null)
  /** OPENING a presentation — every card, chip, badge, `@doc:` reference and
   *  cross-surface jump on the canvas goes through here.
   *
   *  ⚠ A PRESENTATION THAT IS ALREADY IN A WINDOW IS NOT OPENED AGAIN (user
   *  report: the click looked dead): its window comes to the front. Matching
   *  is by the document's own id within this org, never its title or row.
   *
   *  ⚠ ONE CLASS OF READER (USER 2026-10-20 19:03:28Z): an open reader that
   *  can show it comes to the front showing it; otherwise its own agent or
   *  project reader opens on it. Which reader, when several could: the fixed
   *  order in canvas/readers.ts (USER 19:05:36Z). */
  const openDocLatest = useRef<(id: string) => void>(() => {})
  openDocLatest.current = (id: string) => {
    if (!id) return
    if (revealDetachedDocument(slug, id)) return
    if (routeDocument(id, docOwner.get(id) ?? null)) return
    setDocOpening(id)
  }
  // ONE IDENTITY for the life of the canvas, as the mail router's: every card,
  // chip and pointer effect holds it, and the readers it consults change often
  const openDocView = useCallback((id: string) => openDocLatest.current(id), [])
  const openInbox = inboxes.open, openTeam = teams.open, openDogView = dogViews.open
  // a folder request dies with its window, however the window closes (the close
  // button, the menu's toggle, a pin): the next plain open lands on the inbox
  useEffect(() => {
    setNodeInboxFolder((f) => f && !inboxes.ids.includes(f.agent) ? null : f)
  }, [inboxes.ids])
  const toggleDog = useCallback((id: string, keepOpen = false) => {
    openDogView(id, { ensureOpen: keepOpen })
  }, [openDogView])
  // a click on a watchdog chip (or its menu's Open): the user's own dogs have no detail dialog (no owning
  // agent), so they open the project surface that lists the registration; a gone one says so
  const routeDogRef = useRef<(id: string, keepOpen: boolean, dog?: Watchdog) => void>(() => {})
  routeDogRef.current = (id, keepOpen, dog) => {
    // the caller's own dog first (a paged list row is not in the tree's preview), then the tree's
    const w = dog ?? (tree.watchdogs ?? []).find(x => x.id === id)
    if (!w && !isUserName(id.split('/')[0])) { toggleDog(id, keepOpen); return }
    const r = dogClick(w, p => mapRef.current.get(p)?.kind === 'project')
    if (r.to === 'dialog') toggleDog(id, keepOpen)
    else if (r.to === 'listeners' || r.to === 'slots') {
      if (w) setRoutedDogs(prev => prev.some(x => x.id === w.id) ? prev.map(x => x.id === w.id ? w : x) : [...prev, w])
      if (r.to === 'listeners') openListeners(r.project); else openSlots(r.project)
    }
    else if (r.to === 'desk') openProjectDesk(r.project)
    else toast(['This watchdog is no longer available.'])
  }
  // a registration opened from the paged list is not in the tree's eight-dog preview: the project panel it opens shows it too
  const [routedDogs, setRoutedDogs] = useState<Watchdog[]>([])
  const panelTree = useMemo(() => routedDogs.length ? { ...tree, watchdogs: withRoutedDogs(tree.watchdogs ?? [], routedDogs) } : tree, [tree, routedDogs])
  useEffect(() => {
    const open = new Set([...listenersPanels.ids, ...slotsPanels.ids])
    setRoutedDogs(prev => { const keep = prev.filter(w => open.has(w.target.replace(/^@/, ''))); return keep.length === prev.length ? prev : keep })
  }, [listenersPanels.ids, slotsPanels.ids])
  const routeDog = useCallback((id: string, keepOpen = false, dog?: Watchdog) => routeDogRef.current(id, keepOpen, dog), [])
  // every list at once: a dismissed retiree closes its windows in all of
  // them, a rename moves its instances in all of them, and the tree
  // selection keeps every open instance's node
  // (watchdog windows are keyed by dog, not by node: they are not in it)
  const instanceLists = useMemo(() => [configs, inboxes, teams, slotsPanels, listenersPanels, dockets, projectDesks],
    [configs, inboxes, teams, slotsPanels, listenersPanels, dockets, projectDesks])
  const renameLists = useRef<((from: string, to: string) => void)[]>([])
  renameLists.current = [...instanceLists, agentReaders, teamReaders].map(list => list.rename)
  useEffect(() => { if (tree.org_inbox?.enabled === false) setOiOpen(false) }, [tree.org_inbox?.enabled])
  // every Hub contact link of this window reaches the org mailbox through here
  // (agentmentions.tsx `hubAddressMenuEntries`); closed off, the entry says so
  const orgInboxClosed = tree.org_inbox?.enabled === false
  useEffect(() => registerOrgInboxOpener({
    closed: orgInboxClosed,
    open: (address) => {
      setOiJump(null)
      setOiThread(null)
      setOiFeed(null)
      setOiParty({ address, seq: jumpTo(address).seq })
      toggleOrRaiseModal('org-inbox', true, setOiOpen, slug, true)
    },
    // a thread link opens the window AT that thread: its mail only, never the contact's main conversation
    openThread: (address, name) => {
      const peer = threadPeer(address)
      if (!peer) return
      setOiJump(null)
      setOiParty(null)
      setOiFeed(null)
      setOiThread((was) => ({ peer, name, seq: (was?.seq ?? 0) + 1 }))
      toggleOrRaiseModal('org-inbox', true, setOiOpen, slug, true)
    },
    // a feed mention without Hubchat opens the Feeds tab AT that feed (feedrefs.ts `openFeedInOrgInbox`); it views
    openFeed: (hub, feedSlug) => {
      setOiJump(null)
      setOiParty(null)
      setOiThread(null)
      setOiFeed((was) => ({ hub, slug: feedSlug, seq: (was?.seq ?? 0) + 1 }))
      toggleOrRaiseModal('org-inbox', true, setOiOpen, slug, true)
    },
  }), [slug, orgInboxClosed])
  // every surface of this window reads the org's hub threads from ONE store (hubthreads.ts): the chips, a desk
  // header's chips, a thread link's hover and menu, a `@thread:` reference's verdict
  useEffect(() => { if (tree.slug === slug) setHubThreads(slug, tree.org_inbox, tree.net?.hubs ?? null) }, [slug, tree.slug, tree.org_inbox, tree.net?.hubs])
  // Mail hub feeds (4.14.0): what feed chips, the connection list and the Feeds tab judge against (feedrefs.ts)
  useEffect(() => { if (tree.slug === slug) setHubFeeds(slug, { feeds: tree.org_inbox?.feeds, hubs: tree.net?.hubs, threads: tree.org_inbox?.feed_threads }) }, [slug, tree.slug, tree.org_inbox?.feeds, tree.org_inbox?.feed_threads, tree.net?.hubs])
  // the org on screen, for App settings › Mail hub's feed rows (K27)
  useEffect(() => { setFeedsScreenOrg(slug); return () => setFeedsScreenOrg(null) }, [slug])
  usePersistedModalOpen('org-inbox', slug, oiOpen)
  usePersistedModalOpen('agent-list', slug, trayOpen)
  useEffect(() => {
    if (restoredModalOrg.current === slug) return
    if (tree.slug !== slug) return
    const rows = restoredWindows(slug)
    const pinned = readModalOpen(slug)
    // Do not consume the one-shot restoration while protected identities are
    // still omitted. Generation checks run only after exact resolution.
    if ([...rows, ...pinned].some(row => row.restore?.agent
      && !map.has(row.restore.agent) && !nodeKnowledge.absent(row.restore.agent))) return
    restoredModalOrg.current = slug
    const pinnedKind = (kind: string) => pinned.some(r => r.kind === kind && isModalPinned(kind, slug))
    const agent = (kind: string) => restoredAgent(rows.find(r => r.kind === kind), map)
    const pinnedAgent = (kind: string) => {
      const row = pinned.find(r => r.kind === kind && r.restore?.agent)
      return row ? restoredAgent({
        key: `pinned:${slug}:${kind}`, kind, org: slug, open: true,
        rect: { x: 0, y: 0, width: 200, height: 150 }, restore: row.restore,
      }, map) : null
    }
    setLineageId(pinnedKind('lineage') ? (agent('lineage') ?? pinnedAgent('lineage')) : agent('lineage'))
    // EVERY TARGET'S INSTANCE of each per-target surface comes back (docket
    // several-instances-of-the-same-modal-team-slots-i): a popped-out one from
    // its window row, a pinned one from its open marker. Same generation
    // check as before; the window rows first, as before.
    const instances = (kind: string) => [...rows.filter(r => isInstanceKind(r.kind) && baseKind(r.kind) === kind),
      ...pinned.filter(r => isInstanceKind(r.kind) && baseKind(r.kind) === kind && isModalPinned(r.kind, slug))
        .map(r => ({ key: `pinned:${slug}:${r.kind}`, kind: r.kind, org: slug, open: true,
          rect: { x: 0, y: 0, width: 200, height: 150 }, restore: r.restore }))]
    const targets = (kind: string) => [...new Set(instances(kind).map(r => restoredAgent(r, map))
      .filter((id): id is string => !!id))]
    configs.restore(targets('node-config'))
    inboxes.restore(targets('node-inbox'))
    // the docket's scope comes back with it: a Team docket stays one
    const docketRows = instances('agent-docket').filter(r => restoredAgent(r, map))
    setDocketTeam(Object.fromEntries(docketRows.map(r => [restoredAgent(r, map)!, r.restore?.team === true])))
    dockets.restore(targets('agent-docket'))
    teams.restore(targets('agent-team'))
    slotsPanels.restore(targets('project-slots'))
    listenersPanels.restore(targets('project-listeners'))
    projectDesks.restore(targets('project-desk'))
    setOiOpen(pinnedKind('org-inbox') || rows.some(r => r.kind === 'org-inbox'))
    setTrayOpen(pinnedKind('agent-list') || rows.some(r => r.kind === 'agent-list'))
    // Keep a pinned restore target even when watchdog data arrives later; the
    // panel render below already waits for the matching tree entry.
    dogViews.restore(instances('watchdog').map(r => r.restore?.watchdog ?? instanceTarget(r.kind))
      .filter((id): id is string => !!id))
    // every reader comes back on the document it showed (its window row says)
    const readerDocs: Record<string, { id: string }> = {}
    for (const r of [...instances('agent-gallery'), ...instances('team-gallery')])
      if (r.restore?.document && restoredAgent(r, map)) readerDocs[r.kind] ??= { id: r.restore.document }
    setReaderDoc(readerDocs)
    setReaderShown({})
    agentReaders.restore(targets('agent-gallery'))
    teamReaders.restore(targets('team-gallery'))
    // the single document readers of before (the canvas's, the docket's) come
    // back as the reader their document opens in now; their records end here
    const oldReaders = [...rows, ...pinned].filter(r => (r.kind === 'doc' || r.kind === 'doc-docket') && r.restore?.document)
    for (const r of rows) if (r.kind === 'doc' || r.kind === 'doc-docket') closeSavedWindow(r.key)
    for (const kind of ['doc', 'doc-docket']) forgetModalOpen(kind, slug)
    const reopen = [...new Set(oldReaders.map(r => r.restore!.document!))]
    if (reopen.length) queueMicrotask(() => { for (const doc of reopen) openDocView(doc) })
    const unavailable = rows.filter(r => r.restore?.agent && !restoredAgent(r, map))
    if (unavailable.length) toast(['Some saved windows refer to an agent generation that is no longer available.'])
  }, [slug, map, nodeKnowledge, tree.slug])
  // the mail-link router — STABLE identity (Msg is memoized on its props;
  // the ref carries the fresh closure). user_inbox → the eye's mailbox
  // (marking the glow seen, same as its ✉); @ext:/@org:/@mcp: → the org
  // mailbox; anything else → that node's inbox. Dead targets no-op.
  const openMailRef = useRef<MailLinkFn | null>(null)
  openMailRef.current = (m) => {
    if (!m?.id || !m?.to) return
    if (m.to === 'user_inbox') {
      const nw = tree.user_inbox_newest ?? new Date().toISOString()
      localStorage.setItem('orgtree-inbox-seen-' + slug, nw)
      setInboxSeen(nw)
      onInbox?.(m.id)
    } else if (String(m.to).startsWith('@')) {
      setOiParty(null)
      setOiJump({ id: String(m.id), seq: jumpTo(String(m.id)).seq })
      setOiOpen(true)
    } else if (map.has(m.to)) {
      const agent = m.to, id = String(m.id)
      const toInbox = () => {
        setNodeInboxJump({ agent, id, seq: jumpTo(id).seq })
        openInbox(agent, { ensureOpen: true })
      }
      // a mail between the user and this agent or project opens in the user's chat while the chats are on
      mailLinkToChat(slug, id, agent, toInbox)
    }
  }
  const openMail = useCallback<MailLinkFn>((m) => openMailRef.current?.(m), [])
  // a pointer handed down from the shell (the docket's `@mail:` references).
  // It goes through the SAME router as a chat chip's mail link — one routing
  // table, so a box that opens from one surface opens from the other.
  useEffect(() => {
    if (!openMailAt) return
    openMailRef.current?.(openMailAt)
    onOpenMailHandled?.()
  }, [openMailAt, onOpenMailHandled])
  useEffect(() => {
    if (!openDocAt) return
    openDocView(openDocAt)
    onOpenDocHandled?.()
  }, [openDocAt, onOpenDocHandled, openDocView])
  useEffect(() => {
    if (!openDogAt) return
    routeDog(openDogAt, true)
    onOpenDogHandled?.()
  }, [openDogAt, onOpenDogHandled, routeDog])
  // THE DOCKET LIVES IN APP, so a work link is handed straight up rather than
  // half-handled here. The canvas owns the inbox modals and genuinely routes
  // mail; it owns nothing of the docket and should not pretend to.
  const openWork = useCallback<WorkLinkFn>(
    (w) => { if (w?.slug) onWorkItem?.(w.slug) }, [onWorkItem])
  // RETIRED PILE (user spec): archived siblings in a cohort stack into ONE
  // pile so long-running orgs don't fill the canvas with retirees. The FRONT
  // retiree is the interactable card (zoom/desk/inbox/rehire); clicking the
  // visible stack margin opens a picker to bring another to the front.
  const [pileFront, setPileFront] = useState<Record<string, string>>(() => {
    try {
      return JSON.parse(localStorage.getItem('orgtree-pile-' + slug)
        || '{}') as Record<string, string>
    } catch { return {} }
  })
  const [pileOpen, setPileOpen] = useState<string | null>(null)  // parent id whose menu is open
  const setFront = useCallback((parent: string, nid: string) => {
    setPileFront((pf) => {
      const nf = { ...pf, [parent]: nid }
      localStorage.setItem('orgtree-pile-' + slug, JSON.stringify(nf))
      return nf
    })
  }, [slug])
  // D-198: collapsing ACTIVE agents into a stack is opt-in and off by default.
  // Read as state (not by calling crowdPilesOn() inline) so flipping the switch
  // re-piles the canvas under live agents instead of waiting for a reload.
  const crowdPiles = useCrowdPiles()
  const piles = useMemo(() => viewPiles(vroot, pileFront, crowdPiles, hideRetired, shownRetired),
    [vroot, pileFront, crowdPiles, hideRetired, shownRetired])
  const pileByFront = useMemo(() => {
    const out = new Map<string, Pile>()
    for (const p of piles.values()) out.set(p.front, p)
    return out
  }, [piles])
  // member id → its pile, for focus-brings-to-front (ref: centerOn is a
  // stable callback and must read the CURRENT piles mid-gesture)
  const pileOfRef = useRef(new Map<string, Pile>())
  useEffect(() => {
    const out = new Map<string, Pile>()
    for (const p of piles.values()) for (const m of p.list) out.set(m, p)
    pileOfRef.current = out
  }, [piles])
  // folded-away members join the piled-away in the ONE hidden map: no card,
  // no wire, no focus, sparks and audience lines land on the collapsed
  // node standing for them (subtreefold.ts)
  const hiddenMemo = useMemo(() => {
    const h = viewHidden(vroot, piles)
    for (const [id, root] of collapsedView.hiddenBy) if (!h.has(id)) h.set(id, root)
    return h
  }, [vroot, piles, collapsedView])
  const hidden = hiddenMemo
  // COLLAPSE ANIMATION (USER mf5c66ee4352a; foldghost.ts): members a fold just pruned stay drawn as ghosts, their springs kept
  // and aimed at the collapsed node's stack, until every one is at rest — expand's glide, reversed, same springs.
  const foldGhosts = useRef(new Map<string, string>())
  const prevFoldHidden = useRef(collapsedView.hiddenBy)
  useLayoutEffect(() => {
    const reduced = typeof window !== 'undefined' && !!window.matchMedia?.('(prefers-reduced-motion: reduce)').matches
    const next = nextGhosts(prevFoldHidden.current, collapsedView.hiddenBy, foldGhosts.current,
      { reduced, seen: (id) => springs.current.has(id) })
    prevFoldHidden.current = collapsedView.hiddenBy
    const same = next.size === foldGhosts.current.size && [...next].every(([k, v]) => foldGhosts.current.get(k) === v)
    foldGhosts.current = next
    if (!same) setFrame((f) => f + 1)
  }, [collapsedView])
  const chartLayout = useChartLayout()
  const bunchProjects = useProjectBunches()
  const rearrangeBunches = useProjectBunchRearrange()
  const bunches = useMemo(() => bunchProjects ? projectBunches(vroot, hidden, map, hideRetired) : new Map<string, ProjectBunch>(),
    [vroot, hidden, map, bunchProjects, hideRetired])
  const inSameBunch = (a: string, b: string) => !!bunches.get(a) && bunches.get(a) === bunches.get(b)
  // the credit bars' scale, for the org mailbox's clearance (= pxPerCredit below)
  const inboxPxc = useMemo(() => orgPxc(tree), [tree])
  // the open hire draft's bar is drawn as tall as its tier seat + pending grant:
  // the grant it opens with, then whatever DraftNode reports (onGrant)
  const [draftGrant, setDraftGrant] = useState<number | null>(null)
  useEffect(() => { if (!draft) setDraftGrant(null) }, [draft])
  // (a draft project has no bar: a project holds no credits)
  const draftCredits = draft && !draft.project
    ? (seats[draft.tier] ?? 0) + (draftGrant
      ?? draftOpeningGrant(draft, tree.default_top_grant ?? 50, map))
    : undefined
  const target = useMemo(() => {
    const points = canvasTargets(vroot, map, hidden, chartLayout, tree, inboxPxc, draftCredits, bunchProjects, hideRetired, (retiredCounts.get(USER) ?? 0) > 0)
    if (pendingHire) {
      const id = hireArrived ? hireId! : DRAFT
      if (points.has(id)) points.set(id, pendingHire.pos)
    } else {
      const birth = hirePlacement.current, natural = birth && points.get(birth.id)
      if (birth && natural) {
        if (!birth.target) birth.target = { ...natural }
        if (natural.x === birth.target.x && natural.y === birth.target.y) points.set(birth.id, birth.pos)
        else hirePlacement.current = null
      }
    }
    return points
  }, [vroot, map, tree, hidden, chartLayout, inboxPxc, draftCredits, bunchProjects, hideRetired, retiredCounts, pendingHire, hireArrived, hireId])
  const [view, setView] = useState<View>(() => {
    // fit-on-load: center the initial tree in a typical viewport (re-fit against
    // the REAL viewport once mounted — see the mount effect below)
    const t = layout(withDraftTree(tree, null), new Map(), chartLayoutOf(), projectBunchesOn())
    let maxX = 0, maxY = 0
    for (const p of t.values()) { maxX = Math.max(maxX, p.x + 300); maxY = Math.max(maxY, p.y + 260) }
    const z = Math.min(1.3, Math.max(0.35, Math.min(1300 / maxX, 780 / maxY)))
    return { x: Math.max(24, (1400 - maxX * z) / 2), y: 24, z }
  })
  const [, setFrame] = useState(0)
  // WebGL2 wires and sparks (canvas/glwires.ts). `glWires.active` is the only
  // switch between the GL layer and the SVG layer below; every failure mode
  // leaves it false, and the SVG layer then draws exactly what it always did.
  // Compact keeps SVG: its sparks are off anyway, and the phone GPU budget is
  // the one this stage has not measured.
  const [glAllowed] = useState(glWiresAllowed)
  const glWires = useGlWires(glAllowed && !compact)
  const glActiveRef = useRef(false); glActiveRef.current = glWires.active
  const glDrawRef = useRef<(() => void) | null>(null)
  const glDrawViewRef = useRef<((v: View) => void) | null>(null)
  const wiresRef = useRef<Wire[]>([])
  // the camera the DOM last COMMITTED. The GL layer draws with this and never
  // with `viewRef`, which a wheel or pinch writes ahead of the render: the
  // wires must sit exactly under the cards the browser is about to paint.
  const committedViewRef = useRef<View>(view)
  const edgesSvgRef = useRef<SVGSVGElement | null>(null)
  const glStylesRef = useRef<{ sig: string; styles: WireStyles } | null>(null)
  const [dropId, setDropId] = useState<string | null>(null)
  const [replaceHolder, setReplaceHolder] = useState<{ id: string; current: string; multi: boolean; weakOk: boolean
    /** the tile's fourth choice, "Open a thread…" (`tileThreadChoice`): offered to an agent; `why` when it is off */
    thread?: { why?: string } } | null>(null)
  // while a node is over the org mailbox: what dropping it will do (App settings > Org mailbox)
  const [inboxHint, setInboxHint] = useState<string | null>(null)
  // A NODE DROPPED ON A THREAD CHIP (4.9.0, plan section 4.6): what the chip says while the node hovers it, and the
  // question the drop asks where the App setting says to ask first (review 2026-12-04, OT-14)
  const [threadHint, setThreadHint] = useState<string | null>(null)
  // the chip under the pointer or focused: a project-bound thread lights its project's queue and relay lines
  const [hotThread, setHotThread] = useState<HubThread | null>(null)
  // the feed chip under the pointer or focused (Mail hub feeds, 4.14.0; K32): its subscribers are lit
  const [hotFeed, setHotFeed] = useState<HubFeed | null>(null)
  const [threadDrop, setThreadDrop] = useState<{ id: string; project: boolean; peer: string; name: string; replaces: string | null; weakOk: boolean } | null>(null)
  const inboxDragModeRef = useRef(inboxDragMode); inboxDragModeRef.current = inboxDragMode
  const surfaceBody = useSurfaceDocument().body
  useEffect(() => {
    if (tree.org_inbox?.enabled === false || !tree.org_inbox?.visible) {
      // (the tile and the thread chips under it go together: a drop target, hint or lit chip of theirs goes too)
      setDropId(current => current === INBOX || current?.startsWith(THREAD_CHIP) ? null : current)
      setThreadHint(null); setHotThread(null); setHotFeed(null)
    }
  }, [tree.org_inbox?.enabled, tree.org_inbox?.visible])
  // FR-3: desks pinned to screenspace (pins.tsx). Desktop only — the mobile
  // sheet is the phone's window, and startNodeDrag bails on isMobile for
  // reasons (no hover, no cheap escape under a finger) that apply here too.
  const pins = usePins(slug)
  const modalSurfaces = usePinSurfaces()
  const pinnedIds = useMemo(() => new Set(isMobile ? [] : pins.map((p) => p.id)), [pins])

  const viewportRef = useRef<HTMLDivElement | null>(null)
  useLayoutEffect(() => {
    const host = viewportRef.current
    if (host) return adoptPinLayer(slug, host)
  }, [slug])
  // ---------------------------------------------- putting the world away
  const worldRef = useRef<HTMLDivElement | null>(null)
  const slotRef = useRef<HTMLDivElement | null>(null)
  // ⚠ `inert` IS SET HERE AND NOT AS A JSX PROP, and that is not a style
  // preference. This app runs React 18, where `inert` is not a known boolean
  // attribute: `inert={false}` renders `inert="false"`, and because `inert` is
  // a boolean HTML attribute its mere PRESENCE activates it — so the shown
  // canvas would be inert. React 19 omits it correctly; until then the
  // attribute is added and removed explicitly, where the behaviour is visible.
  //
  // AND FOCUS MOVES FIRST. `inert` does not blur what is already focused, and
  // a blurred `document.body` swallows the next keystroke — so anything
  // focused inside the world is handed to the slot container (which is why
  // that container is focusable at all) before the world stops accepting it.
  useLayoutEffect(() => {
    const world = worldRef.current
    if (!world) return
    if (!worldHidden) { world.removeAttribute('inert'); return }
    const active = document.activeElement
    if (active instanceof HTMLElement && world.contains(active)) {
      (slotRef.current ?? viewportRef.current)?.focus?.()
      if (document.activeElement === active) active.blur()
    }
    world.setAttribute('inert', '')
  }, [worldHidden])
  const [viewportSize, setViewportSize] = useState({ w: 0, h: 0 })
  // THE ORG SLOT LIES EXACTLY OVER THE VIEWPORT (user report 2026-09-29,
  // image-17). In the stage's flex column it used to sit BELOW the viewport,
  // so presenting the Attention view squeezed the canvas to a strip instead of
  // hiding it. Both siblings use the same containing block. Preserve fractional
  // bounds: integer offset sizes can round this overlay beyond the window at
  // fractional display scales and make root scrollbars toggle every frame.
  // Shell padding and drag margins are measured rather than restated here.
  const [slotBox, setSlotBox] = useState<{ x: number; y: number; w: number; h: number } | null>(null)
  // ⚠ A VALUE, NOT AN UPDATER (rig finding F1, 2026-10-07). While this
  // update waits at a lower priority, React re-applies it on every
  // higher-priority render from the stale base state; an updater re-run that
  // way returns a NEW object each time, so everything keyed on
  // `viewportSize` saw a fresh identity on every commit and the zoom HUD's
  // layout effect below re-ran and re-scheduled until React gave up
  // ("Maximum update depth exceeded"). A value is re-applied as the same
  // object, and nothing is scheduled when the size did not change.
  const viewportSizeRef = useRef(viewportSize)
  useEffect(() => {
    const el = viewportRef.current
    if (!el) return
    const measure = () => {
      const rect = el.getBoundingClientRect()
      const cur = viewportSizeRef.current
      if (cur.w !== rect.width || cur.h !== rect.height) {
        viewportSizeRef.current = { w: rect.width, h: rect.height }
        setViewportSize(viewportSizeRef.current)
      }
      const parent = el.offsetParent
      const origin = parent?.getBoundingClientRect()
      const parentStyle = parent && el.ownerDocument.defaultView?.getComputedStyle(parent)
      const box = {
        x: rect.left - (origin?.left ?? 0) - (parseFloat(parentStyle?.borderLeftWidth ?? '') || 0) + (parent?.scrollLeft ?? 0),
        y: rect.top - (origin?.top ?? 0) - (parseFloat(parentStyle?.borderTopWidth ?? '') || 0) + (parent?.scrollTop ?? 0),
        w: rect.width, h: rect.height,
      }
      setSlotBox(prev => prev && prev.x === box.x && prev.y === box.y && prev.w === box.w
        && prev.h === box.h ? prev : box)
    }
    measure()
    const observer = new ResizeObserver(measure)
    observer.observe(el)
    // a display resolution or scale change is not guaranteed to resize the
    // element's observed box, so the window-level geometry signals re-measure
    // too; `measure` bails out when nothing actually changed
    const unwatch = onViewportGeometry(el.ownerDocument.defaultView ?? window, measure)
    return () => { observer.disconnect(); unwatch() }
  }, [])
  const spaceRef = useRef<HTMLDivElement | null>(null)
  const bgApplyRef = useRef<((v: View) => void) | null>(null)
  const [glideRect, setGlideRect] = useState<WorldRect | null>(null)
  const glideRectRef = useRef<WorldRect | null>(null)
  const [glideLod, setGlideLod] = useState<'mini' | null>(null)
  const glideLodRef = useRef<'mini' | null>(null)
  const [glideUnfocus, setGlideUnfocus] = useState(false)
  const glideUnfocusRef = useRef(false)
  const baseVisibleRect = worldViewport(view, viewportSize.w, viewportSize.h)
  const visibleRect = baseVisibleRect && glideRect
    ? {
      x: Math.min(baseVisibleRect.x, glideRect.x),
      y: Math.min(baseVisibleRect.y, glideRect.y),
      w: Math.max(baseVisibleRect.x + baseVisibleRect.w, glideRect.x + glideRect.w) - Math.min(baseVisibleRect.x, glideRect.x),
      h: Math.max(baseVisibleRect.y + baseVisibleRect.h, glideRect.y + glideRect.h) - Math.min(baseVisibleRect.y, glideRect.y),
    }
    : (baseVisibleRect ?? glideRect)
  const viewRef = useRef(view)
  const animRef = useRef<number | null>(null)
  const camIntent = useRef<CamIntent | null>(null)
  const fitGeometry = useRef<{ slug: string; canvas: string; whole: string; fitPins: boolean } | null>(null)
  const animBusyRef = useRef(false)  // a camera animation owns the view
  const glidingInRef = useRef(false) // zoom-in glide from zoomed-out view (.space.gliding-in)
  const wheelBusyRef = useRef(false) // a direct-DOM wheel zoom burst owns the view until settle
  const wheelTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null)
  const committedZoomRef = useRef(view.z)
  committedZoomRef.current = view.z
  const committedLodRef = useRef<'mini' | 'norm'>('norm')
  if (!animBusyRef.current && !wheelBusyRef.current) viewRef.current = view
  const focusRef = useRef<string | null>(null)   // №25: the desk the camera rides with
  const keyboardDestination = useRef<string | null>(null)
  const navigationDesks = useRef(new NavigationDeskMemory())
  const publishingCameraFocus = useRef(false)
  const navigationCamera = useRef<{ org: string; id: string | null } | null>(null)
  useEffect(() => {
    keyboardDestination.current = null
    const clear = () => { keyboardDestination.current = null }
    document.addEventListener('pointerdown', clear, true)
    document.addEventListener('focusin', clear, true)
    document.addEventListener('wheel', clear, true)
    return () => {
      document.removeEventListener('pointerdown', clear, true)
      document.removeEventListener('focusin', clear, true)
      document.removeEventListener('wheel', clear, true)
    }
  }, [slug])
  const followRef = useRef<{ id: string; x: number; y: number } | null>(null)
  // an in-flight background pan. sx/sy is where the finger went down and ox/oy
  // the camera at that moment; the pan then writes the camera ABSOLUTELY, as
  // ox + (clientX - sx). lx/ly track where the pointer is NOW, which is what
  // lets any OTHER camera writer re-base ox/oy onto the camera it just wrote
  // (see rebasePan) instead of leaving this origin stale — a stale origin
  // re-applied at a new zoom is what put the whole world off-screen.
  const panRef = useRef<{
    sx: number; sy: number; lx: number; ly: number
    ox: number; oy: number; moved: boolean } | null>(null)
  const middlePanPointer = useRef<number | null>(null)
  const springs = useRef(new Map<string, Spring>())
  // id → {x,y,at}: a node that should MATERIALIZE at a specific spot (a hire
  // replacing its draft card) instead of gliding over from its parent. Lives
  // outside springs because the reaper below deletes any spring whose id the
  // layout doesn't know yet — and the hire response lands frames before the
  // refreshed tree does
  const seedRef = useRef(new Map<string, { x: number; y: number; at: number }>())
  // the hire's card arrived: it starts exactly where the placeholder stood and
  // the placeholder goes in the same commit (a layout effect: no painted frame
  // shows both), whether the feed came before or after the hire's response
  useLayoutEffect(() => {
    if (!hireArrived || !hireId || !pendingHire) return
    const id = hireId, { pos } = pendingHire
    arrivedHires.current.add(pendingHire)
    // A feed-first hire is already successful. Advance before clearing its
    // draft, or the no-draft effect mistakes replacement for Cancel.
    // An org change cannot complete another org's guide with an old request.
    if (pendingHire.slug === slug) firstUseHired(slug, id)
    springs.current.set(id, { ...pos, vx: 0, vy: 0 })
    hirePlacement.current = { id, pos }
    setPendingHire(null)
    draftOrigin.current = null
    draftReturn.current = null
    if (draftTimer.current !== null) clearTimeout(draftTimer.current)
    draftTimer.current = null
    setDraftForm(null)
    setDraft(null)
  }, [hireArrived, hireId, pendingHire, slug])
  // user feature 2026-08-26: initializing an agent opens ITS desk. The id of a
  // hire made HERE (this browser, from the draft form) that is still waiting
  // for its card to exist and settle; the spring tick below does the opening.
  // Same 10s stale bound as seedRef, and for the same reason — the hire
  // response lands frames before the tree that gives the node a position, and
  // a hire whose node never arrives must not strand a camera jump.
  const hireDeskRef = useRef<{ id: string; at: number } | null>(null)
  const targetRef = useRef(target); targetRef.current = target
  const mapRef = useRef(map); mapRef.current = map
  const foregroundRef = useRef(tree.foreground); foregroundRef.current = tree.foreground
  // A jump to an agent a SELECTED tree omitted: the id joins this canvas's
  // tree selection and the jump finishes once the tree carries it, or says so
  // when the backend reports it missing. Never a silent no-op.
  const [pendingJump, setPendingJump] = useState<{ id: string; z: number | null; onCanvas: boolean } | null>(null)
  useEffect(() => { setPendingJump(null) }, [slug])
  // The tree payload replaces ids on a full rename. Keep the prior projection
  // just long enough to distinguish that identity transition from a genuine
  // removal followed by a new hire. Explicit websocket rename mappings are
  // authoritative; session_id matching below is only a bounded fallback for
  // payloads that contain it.
  const previousMapRef = useRef<Map<string, CanvasNode>>(new Map())
  const previousSlugRef = useRef(slug)
  const migrateRename = useCallback((from: string, to: string) => {
    if (!from || !to || from === to) return
    renamePin(slug, from, to)
    renameConvo(slug, from, to)
    migrateClientNodeState(slug, from, to)
    renameDrafts(slug, from, to)
    moveDeskMemory(slug, from, to)
    window.dispatchEvent(new window.CustomEvent('orgtree:desk-rename', { detail: { slug, from, to } }))
    setLineageId((v) => v === from ? to : v)
    // each per-target instance and its pin, marker and window row follow the
    // name (the Team and Listeners windows used to be lost on a rename)
    renameModalInstances(slug, from, to)
    renameWindowRows(slug, from, to)
    for (const list of renameLists.current) list(from, to)
    setDocketTeam((t) => from in t ? Object.fromEntries(Object.entries(t).map(([k, v]) => [k === from ? to : k, v])) : t)
    setProjectDeskFocus((f) => from in f ? Object.fromEntries(Object.entries(f).map(([k, v]) => [k === from ? to : k, v])) : f)
    setSheetId((v) => v === from ? to : v)
  }, [slug])
  const nodeDrag = useRef<{
    id: string; sx: number; sy: number
    bases: Map<string, Pt>; moved: boolean
    reorder?: RingReorderSlot
    bunch?: { ids: string[]; positions: Map<string, Pt>; left: number; right: number; top: number; bottom: number }
    inBunch?: boolean
  } | null>(null)     // {id, sx, sy, ox, oy, moved}
  const draggingId = nodeDrag.current?.moved ? nodeDrag.current.id : undefined
  const draggingInBunch = rearrangeBunches && !!nodeDrag.current?.inBunch
  const ghostOffset = useMemo(() => draggingId && !draggingInBunch ? moveGhostOffset(
    pendingBunch ? withProjectBunchRotation(tree, pendingBunch) : tree, pendingTargets,
    pendingOrders, draggingId, dropId, { draft, seats, pileFront, crowdPiles,
      hideRetired, shownRetired, collapsed: collapsedSubtrees, chartLayout, inboxPxc, draftCredits, bunchProjects, newHirePosition }) : undefined,
  [draggingId, draggingInBunch, dropId, tree, pendingTargets, pendingOrders, draft, seats, pileFront,
    crowdPiles, hideRetired, shownRetired, collapsedSubtrees, chartLayout, inboxPxc, draftCredits, bunchProjects, pendingBunch, newHirePosition])
  const ghostParent = dropId ? springs.current.get(dropId) ?? target.get(dropId) : undefined
  const moveGhost = ghostOffset && ghostParent
    ? { x: ghostParent.x + ghostOffset.x, y: ghostParent.y + ghostOffset.y } : undefined
  // Escape cancels the captured drag before any release can commit it.
  useEffect(() => {
    const cancel = (event: KeyboardEvent) => {
      const d = nodeDrag.current
      if (event.key !== 'Escape' || !d) return
      event.preventDefault()
      nodeDrag.current = null
      setDropId(null)
      for (const [id, base] of d.bases) {
        const spring = springs.current.get(id)
        if (spring) Object.assign(spring, base, { vx: 0, vy: 0 })
      }
      setFrame(f => f + 1)
    }
    const doc = viewportRef.current?.ownerDocument ?? document
    doc.addEventListener('keydown', cancel, true)
    return () => doc.removeEventListener('keydown', cancel, true)
  }, [])
  // mobile pointer bookkeeping (spec §2-⑥): a real per-pointerId map — the
  // desktop path keeps its single panRef untouched. Two pointers = pinch;
  // during a pinch panRef holds a moved:true sentinel so the spring-follow
  // and the tap path both yield (one guard vocabulary, not three).
  const pointersRef = useRef(new Map<number, Pt>())
  const pinchRef = useRef<{ d0: number; z0: number } | null>(null)
  const tapRef = useRef<{ x: number; y: number; t: number; target: Element | null } | null>(null)
  const hiddenRef = useRef(hidden); hiddenRef.current = hidden
  // desktop click-to-focus on the eye (see onPointerDown/onPointerUp): the
  // eye card no longer stops propagation on a bare press — see cards.tsx —
  // so a gesture that starts there now reaches here too. Recorded at
  // pointerDOWN time off the bubbled event's own target, not looked up by
  // world position at release: a stationary press either started on the eye
  // or it didn't, and that fact needs no camera geometry to state.
  const eyePressRef = useRef(false)
  const projectPressRef = useRef<{ id: string; doc: Document } | null>(null)

  const posOf = (id: string): Pt | undefined =>
    pendingHire && (id === DRAFT || id === hireId) ? pendingHire.pos
      : id === INBOX && !targetRef.current.has(INBOX) ? undefined : springs.current.get(id) ?? targetRef.current.get(id)
  // the canvas Agents List's sibling order: by position, top to bottom then
  // left to right — except on rings, which already follow tree order
  // counterclockwise (sorting their siblings by y/x zig-zags across the arc)
  const canvasTrayCompare = () => chartLayout === 'circular' ? null
    : (a: CanvasNode, b: CanvasNode) => {
        const pa = posOf(a.id) ?? { x: 0, y: 0 }
        const pb = posOf(b.id) ?? { x: 0, y: 0 }
        return pa.y - pb.y || pa.x - pb.x
      }
  // Quick chat's superior picker IS the Agents List on screen: the Attention
  // drawer's rows while that view is presented, the canvas tray's
  // otherwise. Read while the picker is open.
  if (agentList) agentList.current = (query, activeOnly = false) => ({
    map: mapRef.current,
    rows: worldHidden ? agentRows(mapRef.current, posOf, { query, activeOnly })
      : trayRows(mapRef.current, { query, activeOnly, compare: canvasTrayCompare() }),
  })

  // ---------------------------------------------- wires: geometry + sparks
  // (the seg builders assert posOf: every caller pre-checks both endpoints)
  // radial wire: centre to centre, trimmed to each card's edge
  const radialSeg = (aId: string, bId: string): Seg => {
    const a = posOf(aId)!, b = posOf(bId)!
    const as = sizeOf(aId), bs = sizeOf(bId)
    const ca = { x: a.x + as.w / 2, y: a.y + as.h / 2 }, cb = { x: b.x + bs.w / 2, y: b.y + bs.h / 2 }
    const dx = cb.x - ca.x, dy = cb.y - ca.y
    const edge = (hw: number, hh: number) =>
      Math.min(hw / (Math.abs(dx) || 1e-9), hh / (Math.abs(dy) || 1e-9))
    const ta = edge(as.w / 2, as.h / 2), tb = edge(bs.w / 2, bs.h / 2)
    return { kind: 'l', pts: [
      { x: ca.x + dx * ta, y: ca.y + dy * ta }, { x: cb.x - dx * tb, y: cb.y - dy * tb }] }
  }
  const treeSeg = (parentId: string, childId: string): Seg => {
    if (inSameBunch(parentId, childId)) return projectBunchLink(posOf(parentId)!, posOf(childId)!)
    if (chartLayout === 'circular') return radialSeg(parentId, childId)
    const a = posOf(parentId)!, b = posOf(childId)!
    const ps = sizeOf(parentId)
    return { kind: 'c', pts: [
      { x: a.x + ps.w / 2, y: a.y + ps.h },
      { x: a.x + ps.w / 2, y: a.y + ps.h + 52 },
      { x: b.x + NODE_W / 2, y: b.y - 52 },
      { x: b.x + NODE_W / 2, y: b.y }] }
  }
  const peerSeg = (lId: string, rId: string): Seg => {
    // ring: neighbours are joined along the ring, nearest edge to nearest edge
    if (chartLayout === 'circular') return radialSeg(lId, rId)
    const a = posOf(lId)!, b = posOf(rId)!
    return { kind: 'l', pts: [
      { x: a.x + sizeOf(lId).w, y: a.y + sizeOf(lId).h * 0.55 },
      { x: b.x, y: b.y + sizeOf(rId).h * 0.55 }] }
  }
  const audSeg = (gId: string, eId: string): Seg => {
    const a = posOf(gId)!, b = posOf(eId)!
    const ga = sizeOf(gId), gb = sizeOf(eId)
    // symmetrical about the grantor (user ruling, made for the overseer):
    // the line leaves the LEFT flank for grantees left of it and the RIGHT
    // flank for grantees right of it — no more always-rightward bulge
    const left = (b.x + gb.w / 2) < (a.x + ga.w / 2)
    const x1 = left ? a.x : a.x + ga.w
    const x2 = left ? b.x : b.x + gb.w
    const y1 = a.y + ga.h / 2, y2 = b.y + gb.h / 2
    const bulge = (64 + Math.abs(y2 - y1) * 0.12) * (left ? -1 : 1)
    return { kind: 'c', pts: [
      { x: x1, y: y1 }, { x: x1 + bulge, y: y1 },
      { x: x2 + bulge, y: y2 }, { x: x2, y: y2 }] }
  }

  // launchSpark is memoised once; the wire builders depend on the chart layout,
  // so it reaches the latest ones through this ref
  const wireRef = useRef({ treeSeg, peerSeg, circular: chartLayout === 'circular' })
  wireRef.current = { treeSeg, peerSeg, circular: chartLayout === 'circular' }
  const sparksRef = useRef<{
    id: number; from: string; to: string; segs: (Seg & { rev: boolean })[]; start: number; segDur: number
  }[]>([])
  const sparkId = useRef(0)
  const refreshSparksRef = useRef<() => void>(() => {})
  const launchSparkRef = useRef<(from: string, to: string) => void>(() => {})
  const pendingBoxSparkRef = useRef<{ from: string; to: string; at: number } | null>(null)
  const abortNodeDragRef = useRef<(e: unknown, id: string) => void>(() => {})
  useEffect(() => {
    const lost = () => { const d = nodeDrag.current; if (d) abortNodeDragRef.current(null, d.id) }
    window.addEventListener('blur', lost)
    return () => window.removeEventListener('blur', lost)
  }, [])   // eslint-disable-line react-hooks/exhaustive-deps
  // the thread chips are not drawn at far zoom: a thread's spark then rides from the mailbox tile
  const threadChipsHiddenRef = useRef(false)
  const audSetRef = useRef(new Set<string>())
  audSetRef.current = new Set((tree.audiences ?? []).map((a) => a.grantor + '→' + a.grantee))

  // audience-line life cycle (user ruling): a NEW grant draws itself in,
  // grantor → grantee, over the same 420ms the message spark takes — the two
  // arrive at the new agent together; a REVOKED grant retracts the same way.
  const AUD_DUR = 420
  const audAnimRef = useRef(new Map<string,
    | { phase: 'in'; t0: number }
    | { phase: 'out'; t0: number; grantor: string; grantee: string }
  >())    // 'g→e' → {phase:'in'|'out', t0, grantor, grantee}
  const audPrevRef = useRef<Set<string> | null>(null)   // null until first sync: lines that
                                          // exist at page load never animate in
  const audRafRef = useRef<number | null>(null)
  const kickAudAnim = useCallback(() => {
    if (audRafRef.current) return
    const loop = () => {
      if (audAnimRef.current.size) {
        setFrame((f) => f + 1)
        audRafRef.current = requestAnimationFrame(loop)
      } else {
        audRafRef.current = null
      }
    }
    audRafRef.current = requestAnimationFrame(loop)
  }, [])
  useEffect(() => {
    const cur = audSetRef.current
    if (audPrevRef.current === null) { audPrevRef.current = new Set(cur); return }
    const prev = audPrevRef.current
    const anim = audAnimRef.current
    const now = performance.now()
    for (const k of cur) {
      if (!prev.has(k) && anim.get(k)?.phase !== 'in') anim.set(k, { phase: 'in', t0: now })
    }
    for (const k of prev) {
      if (!cur.has(k)) {
        const [grantor, grantee] = k.split('→') as [string, string] // nUIA: keys are always built as "<grantor>→<grantee>"
        anim.set(k, { phase: 'out', t0: now, grantor, grantee })
      }
    }
    audPrevRef.current = new Set(cur)
    if (anim.size) kickAudAnim()
  }, [tree.audiences, kickAudAnim])   // eslint-disable-line react-hooks/exhaustive-deps

  // a mail event rides the org's wires: down/up the tree, along the peer line
  // between coworkers, or along a direct audience line when one connects the two
  const sparkSegs = useCallback((from: string, to: string): (Seg & { rev: boolean })[] | null => {
    // compact map: sparks re-render the whole canvas at 60fps for 420ms per
    // mail — the worst paint on a mobile GPU for pure decoration (§5.1 perf)
    if (compactRef.current) return null
    const m = mapRef.current
    const norm = (x: string) => (!x || x === 'user' || x === 'user_inbox' || x === USER) ? USER : x
    // org-mailbox mail (user spec 2026-08-05): a spark rides the mailbox↔node
    // curve — the same facing-sides geometry the audience lines to holders
    // draw — in whichever direction the mail travels. Mail in a hub thread
    // rides from (or to) the THREAD'S node instead of the mailbox tile (user
    // 2026-12-04; hubthreads.ts `sparkBoxNode`, which falls back to the tile
    // when the thread has no node on the canvas).
    const boxOf = (x: string) => sparkBoxNode(x, INBOX, (id) => !threadChipsHiddenRef.current && posOf(id) !== undefined)
    const fromBox = boxOf(from), toBox = boxOf(to)
    if ((fromBox !== null) !== (toBox !== null)) {
      const box = (fromBox ?? toBox)!
      const other = norm(fromBox !== null ? to : from)
      const at = posOf(box), bt = posOf(other)
      if (!at || !bt || (other !== USER && !m.has(other))) return null
      const ga = sizeOf(box), gb = sizeOf(other)
      const left = (bt.x + gb.w / 2) < (at.x + ga.w / 2)
      const x1 = left ? at.x : at.x + ga.w
      const x2 = left ? bt.x + gb.w : bt.x
      const y1 = at.y + ga.h / 2, y2 = bt.y + gb.h / 2
      const bulge = 64 + Math.abs(y2 - y1) * 0.12
      return [{ kind: 'c', pts: [
        { x: x1, y: y1 }, { x: x1 + (left ? -bulge : bulge), y: y1 },
        { x: x2 + (left ? bulge : -bulge), y: y2 }, { x: x2, y: y2 }],
        rev: fromBox === null }]
    }
    const a = norm(from), b = norm(to)
    if (a === b) return null
    // ⚠ presence in `m` is NOT a position (neoja org, 2026-08-12 — a crash,
    // not a cosmetic gap). The seg builders assert `posOf(id)!` and the
    // contract at the top of this block says every caller pre-checks BOTH
    // endpoints; this caller pre-checked the node map instead. A node that
    // the backend returns but `layout` never places — a live lineage bearer
    // whose successor is archived is the case that bit, since bearers are
    // positioned only relative to a positioned successor — then reached
    // `b.x` on undefined and took the WHOLE canvas down, deterministically,
    // on every spark to or from it. Refreshing could not help.
    //
    // The guard is on the ids actually used, not just the endpoints: the
    // tree path walks ancestors and the sibling path walks a row, and any
    // of those may be unplaced for the same reason. An unplaceable spark is
    // simply not drawn — the animation is decoration, and no decoration is
    // worth a blank canvas.
    const placed = (id: string) => posOf(id) !== undefined
    // D-200: watchdog mail originates at a satellite, not an agent. It is
    // deliberately absent from `map` (which only holds TreeNodes), so the
    // ordinary tree-route guard below would reject `dog:<id>` before it ever
    // asked whether the one-shot tombstone supplied a position. Its owner
    // tether is already a direct line; draw the spark on that same line.
    const aDog = a.startsWith('dog:'), bDog = b.startsWith('dog:')
    if (aDog || bDog) {
      const dog = aDog ? a : b
      const owner = aDog ? b : a
      if (!m.has(owner) || !placed(dog) || !placed(owner)) return null
      const dp = posOf(dog)!, op = posOf(owner)!
      return [{ kind: 'l', pts: [
        { x: dp.x + DOG_W / 2, y: dp.y + 4 },
        { x: op.x + NODE_W / 2, y: op.y + NODE_H - 8 },
      ], rev: !aDog }]
    }
    if (!m.has(a) || !m.has(b)) return null
    if (!placed(a) || !placed(b)) return null
    const segs: (Seg & { rev: boolean })[] = []
    const aud = audSetRef.current
    if (aud.has(a + '→' + b) || aud.has(b + '→' + a)) {
      const [g, e] = aud.has(a + '→' + b) ? [a, b] : [b, a]
      segs.push({ ...audSeg(g, e), rev: g !== a })
    } else if (a !== USER && b !== USER && m.get(a)?.parent === m.get(b)?.parent) {
      // the spark runs along the drawn neighbour lines, which pass project nodes by
      const sibs = peerOrder((m.get(m.get(a)!.parent!)?.children ?? []).map((c) => c.id)
        .filter((k) => m.has(k) && k !== DRAFT && placed(k) && (k === a || k === b || m.get(k)?.kind !== 'project')),
        targetRef.current, wireRef.current.circular)
      const ia = sibs.indexOf(a), ib = sibs.indexOf(b)
      if (ia < 0 || ib < 0) return null
      const step = ia < ib ? 1 : -1
      for (let i = ia; i !== ib; i += step) {
        segs.push({ ...wireRef.current.peerSeg(sibs[Math.min(i, i + step)]!, sibs[Math.max(i, i + step)]!), // nUIA: i walks ia..ib, both valid indices
          rev: step < 0 })
      }
    } else {
      const chain = (id: string) => {
        const out = [id]
        let c = id
        while (c !== USER) { c = m.get(c)?.parent ?? USER; out.push(c) }
        return out
      }
      const ca = chain(a), cb = chain(b)
      if (!ca.every(placed) || !cb.every(placed)) return null
      const inB = new Set(cb)
      const lca = ca.find((k) => inB.has(k))!   // both chains end at USER
      for (let i = 0; ca[i] !== lca; i++) segs.push({ ...wireRef.current.treeSeg(ca[i + 1]!, ca[i]!), rev: true }) // nUIA: lca ∈ ca ⇒ i+1 stays in range
      let prev = lca
      for (const k of cb.slice(0, cb.indexOf(lca)).reverse()) {
        segs.push({ ...wireRef.current.treeSeg(prev, k), rev: false })
        prev = k
      }
    }
    return segs.length ? segs : null
  }, [])   // eslint-disable-line react-hooks/exhaustive-deps

  // A spark records its endpoints, not a path: its wire moves while the layout
  // animates (an inbox or agent added, one removed, a collapse, a reorder), so
  // the segments are re-read from the live geometry whenever it is drawn and the
  // spark keeps only its progress. A wire that is gone ends the spark.
  const refreshSparks = () => {
    const list = sparksRef.current
    if (!list.length) return
    const live: typeof list = []
    for (const sp of list) {
      const segs = sparkSegs(sp.from, sp.to)
      if (segs) { sp.segs = segs; live.push(sp) }
    }
    if (live.length !== list.length) sparksRef.current = live
  }
  refreshSparksRef.current = refreshSparks

  const launchSpark = useCallback((from: string, to: string) => {
    const segs = sparkSegs(from, to)
    if (!segs) {
      // the org's FIRST outside mail (either way): the mail frame lands before
      // the tree refresh that makes the inbox node exist, so there is nothing
      // to spark into yet. Hold it; the frame loop plays it once the node is
      // laid out (user 2026-11-07: "no spark" on the first outside mail)
      const isBox = (x: string) => sparkBoxNode(x, INBOX, () => false) !== null
      const other = isBox(from) ? to : from
      const norm = (x: string) => (!x || x === 'user' || x === 'user_inbox' || x === USER) ? USER : x
      if (!compactRef.current && isBox(from) !== isBox(to) && !targetRef.current.has(INBOX)
        && (norm(other) === USER || mapRef.current.has(norm(other)))) {
        pendingBoxSparkRef.current = { from, to, at: performance.now() }
        wakeSprings()
      }
      return
    }
    sparksRef.current.push({ id: ++sparkId.current, from, to, segs, start: performance.now(), segDur: 420 })
    wakeSprings()
    if (!glActiveRef.current) setFrame((f) => f + 1)   // GL: the frame loop draws it
  }, [sparkSegs])

  useEffect(() => { if (mailEvt) launchSpark(mailEvt.from, mailEvt.to) },
    [mailEvt, launchSpark])
  // a spark held for an inbox that did not exist yet plays from the frame loop
  // once the node exists (its path then follows the gliding layout, see
  // refreshSparks). A held spark older than BOX_SPARK_HOLD_MS is dropped.
  launchSparkRef.current = launchSpark
  useEffect(() => {
    window.__spark = launchSpark        // dev/demo hook
    return () => { if (window.__spark === launchSpark) delete window.__spark }
  }, [launchSpark])

  // org-relative credit scale: sole top-level holder = exactly one card
  // height; with many holders the TYPICAL bar ≈1.25× the card, the biggest
  // clamped at 1.6×. A bar spans the node's WHOLE holding (seat + grant,
  // seat block at the foot).
  // ⚠ Derived from TOP-LEVEL holdings ONLY (user ruling): sub-reallocations
  // re-partition circulation and must never move any other bar.
  const pxPerCredit = useMemo(() => orgPxc(tree), [tree])

  // The websocket carries the authoritative old→new mapping. This is needed
  // when a rename also changes session_id (compaction/reseed/provider handoff),
  // where the polling fallback below cannot safely infer identity.
  useEffect(() => {
    const onRename = (ev: Event) => {
      const d = (ev as CustomEvent<{ slug?: string; renames?: Record<string, string> }>).detail
      if (!d || d.slug !== slug || !d.renames) return
      Object.entries(d.renames).forEach(([from, to]) => migrateRename(from, to))
    }
    window.addEventListener('orgtree:rename', onRename)
    return () => window.removeEventListener('orgtree:rename', onRename)
  }, [migrateRename, slug])

  useEffect(() => {
    if (tree.slug !== slug) return
    if (previousSlugRef.current !== slug) {
      previousSlugRef.current = slug
      previousMapRef.current = map
      return
    }
    const previous = previousMapRef.current
    const oldBySession = new Map<string, string>()
    const sessionOf = (n: CanvasNode): string | null => {
      const sid = (n as CanvasNode & { session_id?: unknown }).session_id
      return typeof sid === 'string' && sid ? sid : null
    }
    for (const [id, n] of previous) {
      const sid = sessionOf(n)
      if (sid && nodeKnowledge.absent(id)) oldBySession.set(sid, id)
    }
    for (const [id, n] of map) {
      const sid = sessionOf(n)
      const from = sid ? oldBySession.get(sid) : undefined
      if (!from || previous.has(id)) continue
      migrateRename(from, id)
    }
    previousMapRef.current = map
  }, [map, migrateRename, slug, tree.slug, nodeKnowledge])

  // composer drafts are keyed per node id and freed slugs are re-minted by
  // later hires (review): sweep drafts whose node no longer exists at all,
  // so a namesake never inherits a dead agent's unsent instruction.
  // Archived nodes stay in `map` — their queued-until-rehire drafts survive.
  useEffect(() => {
    // ⚠ props can be mismatched for a commit: on an org switch `slug` is the
    // new org while `tree` is still the old payload (App swaps the tree only
    // when its fetch resolves, and this component is not keyed by slug). A
    // sweep in that window prunes the NEW org's storage against the OLD org's
    // node set — nearly everything. Only sweep when the two agree.
    if (tree.slug !== slug) return
    sweepAbsentDrafts(slug, nodeKnowledge.absent)
  }, [map, slug, tree.slug, nodeKnowledge])

  // G6: the SAME sweep for every other id-keyed client store. `orgtree-eyemin-`
  // (which direct lines are collapsed), `-eyeseen-` (which ones have been seen,
  // so a new one arrives minimized) and `-pile-` (which retiree fronts its
  // stack) all key on node ids and none of them was ever pruned. They grew
  // across the org's entire hire/fire history, and a pile front could name a
  // node that no longer exists. Client-owned state is legitimate — client-owned
  // state that outlives what it refers to is just a slower kind of stale.
  useEffect(() => {
    if (!map.size) return              // never prune against a not-yet-loaded tree
    if (tree.slug !== slug) return     // mismatched-props window — see the draft sweep
    sweepAbsentPreferences(slug, nodeKnowledge.absent)
    // `orgtree-pins-<slug>` (FR-3): a pinned window whose agent was DISSOLVED
    // (gone from the tree — a retired agent stays in `map` and keeps its
    // window). Same two guards above; a window vanishing deserves a word.
    for (const id of prunePins(slug, (id) => !nodeKnowledge.absent(id))) {
      dropConvo(slug, id)
      toast([`${id} is gone from the org — its pinned window closed`])
    }
  }, [map, slug, tree.slug, toast, nodeKnowledge])

  // ------------------------------------------------------- the spring engine
  // ⚠ THE LOOP SLEEPS AT REST (4.8.1 perf fix 3). It used to call requestAnimationFrame again on every
  // frame, forever: an idle window paid a tick per frame, and the tick's scroll check forced a style
  // flush each time something had dirtied styles (perf check 4.8.0: 300 recalculations per quiet 10 s
  // in a Primordial Engine window). It now stops after a frame with nothing to do and `wakeSprings`
  // starts it again. EVERY COMMIT wakes it (the effect after this one: new layout targets, fold
  // ghosts and the focused id all arrive by render), and so does every writer of a ref it reads
  // outside a render: a spark, a held box spark, a node drag, a hire's seed or desk. A new writer of
  // such a ref must call `wakeSprings()` too, or its change waits for the next commit.
  const springWakeRef = useRef<() => void>(() => {})
  const wakeSprings = useCallback(() => springWakeRef.current(), [])
  useEffect(() => {
    let raf = 0, last = performance.now(), running = false, disposed = false
    // the native-scroll self-heal below is told by the viewport's own scroll event, not by reading
    // scrollLeft every frame (a forced style flush); the first tick after each wake still checks once
    let scrolled = true, listened: HTMLElement | null = null
    const onScroll = () => { scrolled = true; wake() }
    const wake = () => {
      if (running || disposed) return
      running = true
      last = performance.now()
      raf = requestAnimationFrame(tick)
    }
    springWakeRef.current = wake
    const tick = (t: number) => {
      const dt = Math.min(0.033, Math.max(0, t - last) / 1000); last = t
      let active = false
      // one engine frame (foldghost.ts advanceSprings): ordinary springs to their layout targets; a collapsing member glides to
      // its collapsed node's stack on its kept spring and goes once at rest — and is NOT also pulled to its layout target
      const frame = advanceSprings({
        targets: targetRef.current, springs: springs.current, ghosts: foldGhosts.current, dt,
        birth: (id, tgt) => {
          const seed = seedRef.current.get(id)
          if (seed) seedRef.current.delete(id)
          const par = mapRef.current.get(id)?.parent
          const ps = !seed && par && springs.current.get(par)
          return seed ? { x: seed.x, y: seed.y, vx: 0, vy: 0 }
            : ps ? { x: ps.x, y: ps.y, vx: 0, vy: 0 }
                 : { x: tgt.x, y: tgt.y, vx: 0, vy: 0 }
        },
        frozen: (id) => !!(nodeDrag.current?.moved && nodeDrag.current.bases?.has(id)),
      })
      if (frame.active) active = true
      const held = pendingBoxSparkRef.current
      if (held && targetRef.current.has(INBOX)) {
        pendingBoxSparkRef.current = null
        if (performance.now() - held.at <= BOX_SPARK_HOLD_MS) launchSparkRef.current(held.from, held.to)
      }
      for (const [id, sd] of seedRef.current) {   // a hire that never landed
        if (t - sd.at > 10000) seedRef.current.delete(id)
      }
      // self-heal native scroll: the viewport pans by transform only, but
      // focusing an off-screen element (a spawned draft's name input) makes
      // the browser scroll the overflow:hidden box — which shears the HUD and
      // tray off the canvas and corrupts every centerOn until reload
      const vpEl = viewportRef.current
      if (vpEl !== listened) {
        listened?.removeEventListener('scroll', onScroll)
        vpEl?.addEventListener('scroll', onScroll, { passive: true })
        listened = vpEl; scrolled = true
      }
      if (scrolled) {
        scrolled = false
        if (vpEl && (vpEl.scrollLeft || vpEl.scrollTop)) {
          vpEl.scrollLeft = 0
          vpEl.scrollTop = 0
        }
      }
      // №25: the camera rides the focused desk. A hire ANYWHERE re-anchors
      // the whole layout (eye at x=6000), which used to slide the desk you
      // were typing into ~1000 screen px out of the window — follow the
      // focused node's per-frame spring delta instead. Camera animations and
      // manual pans own the view; the follow yields to them.
      //
      // ENGAGING ONLY AT REST. Cancelling the spring delta holds the node at a
      // FIXED SCREEN OFFSET — whatever offset it had on the frame the follow
      // engaged. That is the whole point while the layout re-anchors under a
      // settled node, and it is a trap the moment the follow engages on a node
      // still in flight: the distance the spring had left to travel is exactly
      // the distance the node is off-centre, and cancelling that motion freezes
      // it there for good. The card never arrives.
      //
      // The reachable case is a camera animation, because it suppresses the
      // follow while it runs and hands it back the instant it lands: centerOn
      // aims at the node's layout TARGET, so if the spring is still short of
      // that target when the glide ends, the follow engages on precisely the
      // gap and pins it. A fresh hire is the common way in — the card's birth
      // spring is still gliding in from the draft's seed.
      //
      // So gate ENGAGEMENT on the node having arrived. Once engaged it stays
      // engaged and rides every later disturbance exactly as before, which is
      // what keeps №25 intact; a node that is still travelling is simply left
      // alone to finish, and the camera holds still while it lands.
      const fid = focusRef.current
      // a focused node the follow has not engaged on yet keeps the loop awake until it does
      // (also while a pan or a glide holds the follow off: it engages the moment they end, which may
      // bring no commit to wake the loop)
      let followPending = !!fid && (animBusyRef.current || wheelBusyRef.current || !!panRef.current) && followRef.current?.id !== fid
      if (fid && !animBusyRef.current && !wheelBusyRef.current && !panRef.current) {
        const s = springs.current.get(fid)
        const tgt = targetRef.current.get(fid)
        if (s && tgt) {
          const prev = followRef.current
          if (prev && prev.id === fid) {
            const dx = s.x - prev.x, dy = s.y - prev.y
            if (dx || dy) {
              const cur = viewRef.current
              const nv = { ...cur, x: cur.x - dx * cur.z, y: cur.y - dy * cur.z }
              viewRef.current = nv
              setView(nv)
            }
            followRef.current = { id: fid, x: s.x, y: s.y }
          } else if (atRest(s, tgt)) {
            followRef.current = { id: fid, x: s.x, y: s.y }
          } else followPending = true
        }
      } else {
        followRef.current = null
      }
      // a fresh hire opens its own desk (user feature 2026-08-26). The hire
      // response carries only an id: the card does not exist until the
      // refreshed tree lands, and its birth spring then glides in from the
      // draft's seed. BOTH have to finish before the camera moves —
      //  · no layout entry yet, and there is nothing to centre on;
      //  · a card still travelling is a card the camera would centre on where
      //    it is going to be, not where it is.
      // ⚠ The second half is now BELT-AND-BRACES, and deliberately kept. It
      // was load-bearing when written: the follow above froze whatever screen
      // offset it engaged at, so centring mid-glide left the card off-centre
      // permanently. `6ad71b3` fixed that at the source — the follow only
      // ENGAGES on a node that has arrived — so the freeze can no longer
      // happen here even without this wait (its author verified that by
      // removing this condition against the fix: green). Kept anyway, for one
      // reason worth more than the frame it costs: it makes this feature
      // correct on its own terms rather than by borrowing a guarantee from a
      // gate three blocks up that nothing here would notice losing. If you
      // remove it, `deskinit.test.tsx` §5 is the check that should fail.
      // Yields to a live gesture exactly as that follow does: a drag, a pinch
      // or another camera animation owns the view, and the hire waits a frame.
      const hd = hireDeskRef.current
      if (hd) {
        // (stamped and compared on the SAME clock — `performance.now()`, not
        // the rAF timestamp `t`. The two share an origin in a browser, so
        // either reads correctly there; only one of them does under a rig
        // whose rAF hands out a mocked `Date.now()`, and a bound that expires
        // instantly under test is a feature no test can reach.)
        if (!hireAutoFocusOn() || performance.now() - hd.at > 10000) hireDeskRef.current = null
        else if (sheetGate()) {
          // the sheet IS the desk here (D-123/D-125) and needs no camera —
          // only a node the tree already knows about
          if (mapRef.current.has(hd.id)) {
            hireDeskRef.current = null
            setSheetId(hd.id)
          }
        } else if (!animBusyRef.current && !wheelBusyRef.current && !panRef.current) {
          // (the spring loop at the top of this same tick has already created
          // a spring for every laid-out id, so a target with no spring means
          // the card is not real yet — wait, don't centre on a phantom)
          // `atRest`, not a threshold of this block's own: arrival is defined
          // once, next to the loop that snaps on it, and the follow reads the
          // same predicate. The hand-rolled `|Δpos| < 1` that stood here was a
          // second spelling of the same idea AND a weaker one — position-only,
          // so it admitted a card travelling at speed through a near-target
          // frame, which is the one case where "settled" was most wrong.
          const tp = targetRef.current.get(hd.id)
          const sp = springs.current.get(hd.id)
          if (tp && sp && atRest(sp, tp)) {
            hireDeskRef.current = null
            centerRef.current?.(hd.id)
          }
        }
      }
      // sparks: under WebGL they are drawn straight from `sparksRef` by
      // `glDrawRef` below, WITHOUT a React commit — moving a 3px dot used to
      // re-render the whole canvas every frame (G0: ~3.4 of 4.7 ms/frame).
      // Under SVG they are React elements, so they still need the commit.
      const hadSparks = sparksRef.current.length > 0
      if (hadSparks) {
        const now = performance.now()
        sparksRef.current = sparksRef.current.filter(
          (sp) => now < sp.start + sp.segs.length * sp.segDur + 60)
        if (!glActiveRef.current) active = true
      }
      if (active || nodeDrag.current?.moved) setFrame((f) => f + 1)   // the commit redraws GL too
      else if (hadSparks && glActiveRef.current) glDrawRef.current?.()   // incl. the frame that clears the last one
      // anything still moving or waiting keeps the next frame; otherwise sleep until a wake
      // (`hadSparks` is read BEFORE the filter, so the frame that clears the last spark still runs)
      const busy = active || hadSparks || followPending || !!nodeDrag.current
        || seedRef.current.size > 0 || !!pendingBoxSparkRef.current || !!hireDeskRef.current
        || foldGhosts.current.size > 0
      if (busy && !disposed) raf = requestAnimationFrame(tick)
      else running = false
    }
    wake()
    return () => {
      disposed = true; running = false
      cancelAnimationFrame(raf)
      listened?.removeEventListener('scroll', onScroll)
      springWakeRef.current = () => {}
    }
  }, [])
  // Targeted wake effect lives below `focusId` so pure camera commits never wake the spring loop.

  // ------------------------------------------------------------- camera math

  // THE CAMERA INVARIANT (user bug 2026-08-26 — "the drag location is updated
  // to a dramatically far away location, making all panels invisible").
  //
  // A background pan does not accumulate deltas; it re-derives the camera from
  // the origin captured at pointerdown, `x = ox + (clientX - sx)`. That makes
  // the pan authoritative over x/y for as long as a finger is down — so ANY
  // other writer of the camera must leave `ox/oy` agreeing with what it wrote,
  // or the very next pointermove silently reverts it. Reverting an x/y that
  // was computed for one zoom level back onto a different zoom level is not a
  // small jitter: the correct x for a world point is `mx - wx*z`, and wx runs
  // into the thousands (the eye sits at world x=6000), so a single wheel notch
  // mid-drag threw the world tens of thousands of px off-screen.
  //
  // Two writers are subject to this: the wheel (below) and animateTo (here).
  // pointerdown already cancels a running animation, so the animation case is
  // only reachable when a glide STARTS during a drag — which centerOn's buried
  // pile-member path does, by deferring itself two frames.
  //
  // Call this after every camera write, with the view actually written. The
  // pan continues from there, still carrying the delta the user has already
  // travelled (lx/ly - sx/sy).
  const rebasePan = useCallback((nv: View) => {
    const d = panRef.current
    if (!d) return
    d.ox = nv.x - (d.lx - d.sx)
    d.oy = nv.y - (d.ly - d.sy)
  }, [])

  const applyGlideDom = useCallback((nv: View) => {
    const sp = spaceRef.current
    if (sp) sp.style.transform = `translate(${nv.x}px, ${nv.y}px) scale(${nv.z})`
    bgApplyRef.current?.(nv)
    glDrawViewRef.current?.(nv)
  }, [])

  const cancelWheel = useCallback((syncView: boolean) => {
    if (wheelTimerRef.current !== null) {
      clearTimeout(wheelTimerRef.current)
      wheelTimerRef.current = null
    }
    const wasBusy = wheelBusyRef.current
    wheelBusyRef.current = false
    if (wasBusy && syncView) setView(viewRef.current)
    if (wasBusy && (focusRef.current || hireDeskRef.current)) wakeSprings()
  }, [wakeSprings])

  const cancelGlide = useCallback((syncView: boolean) => {
    if (animRef.current !== null) {
      cancelAnimationFrame(animRef.current)
      animRef.current = null
    }
    const wasBusy = animBusyRef.current
    animBusyRef.current = false
    glidingInRef.current = false
    spaceRef.current?.classList.remove('gliding', 'gliding-in')
    if (glideRectRef.current !== null) {
      glideRectRef.current = null
      setGlideRect(null)
    }
    if (glideLodRef.current !== null) {
      glideLodRef.current = null
      setGlideLod(null)
    }
    if (glideUnfocusRef.current) {
      glideUnfocusRef.current = false
      setGlideUnfocus(false)
    }
    if (wasBusy && syncView) setView(viewRef.current)
    if (wasBusy && (focusRef.current || hireDeskRef.current)) wakeSprings()
  }, [wakeSprings])

  useEffect(() => () => {
    if (animRef.current !== null) cancelAnimationFrame(animRef.current)
    animRef.current = null
    animBusyRef.current = false
    glidingInRef.current = false
    glideUnfocusRef.current = false
    if (wheelTimerRef.current !== null) clearTimeout(wheelTimerRef.current)
    wheelTimerRef.current = null
    wheelBusyRef.current = false
  }, [])

  const animateTo = useCallback((to: View, ms = 460) => {
    // every glide drops the intent; the command that ordered it re-asserts
    // afterwards, so an UNCLAIMED camera move releases the follow
    camIntent.current = null
    cancelWheel(false)
    if (animRef.current !== null) {
      cancelAnimationFrame(animRef.current)
      animRef.current = null
    }
    const from = { ...viewRef.current }
    noteStallZoom(from.z, to.z)
    const glidingIn = to.z > from.z && from.z < Z_DESK
    animBusyRef.current = true
    glidingInRef.current = glidingIn
    spaceRef.current?.classList.add('gliding')
    spaceRef.current?.classList.toggle('gliding-in', glidingIn)
    // Pre-mount destination cards before a zoom-out or pan glide so they never
    // pop in at k = 1, while skipping any start commit on zoom-in.
    const vpSz = viewportSizeRef.current
    let nextLod: 'mini' | null = null
    if (vpSz.w > 0 && vpSz.h > 0) {
      const fromR = worldViewport(from, vpSz.w, vpSz.h)
      const toR = worldViewport(to, vpSz.w, vpSz.h)
      const enclosed = !!(fromR && toR
        && toR.x >= fromR.x && toR.y >= fromR.y
        && toR.x + toR.w <= fromR.x + fromR.w && toR.y + toR.h <= fromR.y + fromR.h)
      if (fromR && toR && !enclosed) {
        const x = Math.min(fromR.x, toR.x), y = Math.min(fromR.y, toR.y)
        const u: WorldRect = {
          x, y,
          w: Math.max(fromR.x + fromR.w, toR.x + toR.w) - x,
          h: Math.max(fromR.y + fromR.h, toR.y + toR.h) - y,
        }
        glideRectRef.current = u
        setGlideRect(u)
      } else if (glideRectRef.current !== null) {
        glideRectRef.current = null
        setGlideRect(null)
      }
      // Zooming out to a far overview (z < Z_MINI) on a measured viewport:
      // mount destination cards directly in mini LOD instead of mounting full
      // norm CardFaces only to unmount them at settle.
      if (from.z >= Z_MINI && to.z < Z_MINI) nextLod = 'mini'
    }
    if (glideLodRef.current !== nextLod) {
      glideLodRef.current = nextLod
      setGlideLod(nextLod)
    }
    // Zooming out from an open desk (or redirecting a mid-flight zoom-out that
    // already passed below Z_DESK): unmount the desk on frame 0 so the closing
    // transcript layers are never rasterized across the glide while the card
    // face and destination cards appear in the same commit.
    const nextUnfocus = (from.z >= Z_DESK && to.z < Z_DESK) || (glideUnfocusRef.current && from.z < Z_DESK)
    if (glideUnfocusRef.current !== nextUnfocus) {
      glideUnfocusRef.current = nextUnfocus
      setGlideUnfocus(nextUnfocus)
    }
    const t0 = performance.now()
    const step = (t: number) => {
      const k = Math.min(1, (t - t0) / ms), e = ease(k)
      const nv = {
        x: from.x + (to.x - from.x) * e,
        y: from.y + (to.y - from.y) * e,
        z: from.z + (to.z - from.z) * e,
      }
      // the glide owns the camera frame by frame, so the re-base is per frame
      // too — and the ref write keeps a pointerdown landing mid-glide from
      // snapshotting a camera one commit out of date
      rebasePan(nv)
      viewRef.current = nv
      applyGlideDom(nv)
      if (k < 1) {
        animRef.current = requestAnimationFrame(step)
      } else {
        animRef.current = null
        animBusyRef.current = false
        glidingInRef.current = false
        spaceRef.current?.classList.remove('gliding', 'gliding-in')
        if (glideRectRef.current !== null) {
          glideRectRef.current = null
          setGlideRect(null)
        }
        if (glideLodRef.current !== null) {
          glideLodRef.current = null
          setGlideLod(null)
        }
        if (glideUnfocusRef.current) {
          glideUnfocusRef.current = false
          setGlideUnfocus(false)
        }
        setView(nv)
        if (focusRef.current || hireDeskRef.current) wakeSprings()
      }
    }
    animRef.current = requestAnimationFrame(step)
  }, [rebasePan, applyGlideDom, cancelWheel, wakeSprings])

  // w14aace89: the region every camera command aims at — the largest pin-free
  // rectangle of the viewport, chosen by AREA and INDEPENDENT of what is being
  // focused (user ruling 2026-09-05). Agent focus, the switchboard, full view
  // and zoom buttons therefore all agree on one visible free space; the target
  // is fitted or anchored inside it afterwards rather than choosing it.
  //
  // Pins are viewport-local (pins.tsx `clampRect` bounds x into [0, vp.w-w],
  // and PinLayer sets left/top straight from the rect), which is the same
  // space `focusView` already does its `vp.width / 2` arithmetic in — so they
  // drop in with no transform. Desktop only: `pinnedIds` above empties on
  // mobile, and so does this.
  //
  // ⚠ THE PINS COME THROUGH A REF ON PURPOSE. `focusView`/`fitView` are built
  // with an EMPTY dependency list, and `centerOn` -> the `focusAgent` effect
  // hangs off their identity. Depending on `pins` directly would rebuild those
  // callbacks every time a pin moved and re-fire that effect, snapping the
  // camera back to the focused agent mid-drag. Reading the latest pins through
  // a ref keeps the identities stable while still using current geometry.
  //
  // ⚠ A STORED PIN RECT IS NOT WHERE THE WINDOW IS. PinWindow draws
  // `clampRect(pin.rect, vp)` against the CURRENT viewport and keeps the
  // stored rect, so the placement comes back when the window grows again. The
  // region must therefore clamp the stored rects the same way: after a window
  // or display shrink the unclamped rects describe where the windows USED to
  // be, and the camera aimed at canvas a window now covers. Modal surfaces
  // register the rect they draw, so they are already current.
  const pinRectsRef = useRef<{ stored: PinRect[]; modal: PinRect[] }>({ stored: [], modal: [] })
  pinRectsRef.current = isMobile ? { stored: [], modal: [] } : {
    stored: pins.map((p) => p.rect),
    modal: modalSurfaces.filter(p => p.org === slug && p.modal).map(p => p.rect),
  }
  const pinRectsKey = () => [pinRectsRef.current.stored, pinRectsRef.current.modal]
    .map((l) => l.map((p) => `${p.x},${p.y},${p.w},${p.h}`).join(';')).join('|')
  // same reason as the rects above: `centerOn` is built with a stable identity
  // and must not be rebuilt every time a pin moves
  const pinnedIdsRef = useRef<Set<string>>(new Set())
  pinnedIdsRef.current = pinnedIds
  // MEASURED COST (review 2026-09-05): the search is 0.191 ms/call at PIN_MAX
  // = 8 pins with all-distinct edges, on a 1920x1080 viewport — 0.005 ms at
  // one pin. That is affordable once, but this is read from `nearestId` and
  // from the eye's render, both of which re-run on EVERY animation frame while
  // the camera glides. The region does not depend on the camera at all: only
  // on the viewport size and the pin geometry. So cache on exactly those, and
  // a whole glide costs one search instead of one per frame.
  const regionCache = useRef<{ key: string; val: Region } | null>(null)
  // THE FREE REGION beside pinned windows and modals, whatever the camera does: the edge jump cards place against it.
  const freeRegionOf = useCallback((vp: { width: number; height: number }): Region => {
    const box = { x: 0, y: 0, w: vp.width, h: vp.height }
    const key = `${vp.width}x${vp.height}|` + pinRectsKey()
    const hit = regionCache.current
    if (hit && hit.key === key) return hit.val
    // ⚠ AN UNMEASURED VIEWPORT IS NOT AN OBSTRUCTED ONE (regression caught by
    // swbrecenter.test.tsx). Before first paint — and under jsdom, which
    // reports every rect as zero — `getBoundingClientRect()` is 0x0.
    // `clearRegion` correctly calls a zero-area viewport 'blocked', because a
    // rectangle with no area genuinely holds nothing; but the CALLER must not
    // read "I have not measured yet" as "pins cover everything" and refuse to
    // move the camera. It reports the full box instead, which is exactly the
    // pre-w14aace89 behaviour for that case.
    if (box.w <= 0 || box.h <= 0) return { rect: box, status: 'full' }
    // clamped into THIS box, the frame the region is computed in. PinLayer
    // clamps into the padding box, 1px inside per side in the product CSS, so
    // the two differ by at most the border — well inside PIN_GAP, which every
    // obstacle is grown by anyway.
    const size = { w: vp.width, h: vp.height }
    const { stored, modal } = pinRectsRef.current
    const val = clearRegion(box, [...stored.map((r) => clampRect(r, size)), ...modal])
    regionCache.current = { key, val }
    return val
  }, [])
  // THE CAMERA'S REGION. "Fit the view around pinned windows" (Display, on by default; USER 2026-11-27 m56eddd849c57,
  // mc5532e448c3b "Ignore pinned windows entirely"): on, the free region above; off, the whole viewport, so Fit, Focus,
  // zoom and the desk/eye gates that must agree with them ignore pins. A ref keeps this identity stable, as `regionOf`
  // always was; the AVAILABLE CANVAS effect below keeps a toggle from moving the camera by itself.
  const fitPins = useFitAroundPins().enabled
  const fitPinsRef = useRef(fitPins)
  fitPinsRef.current = fitPins
  const regionOf = useCallback((vp: { width: number; height: number }): Region =>
    fitPinsRef.current ? freeRegionOf(vp) : { rect: { x: 0, y: 0, w: vp.width, h: vp.height }, status: 'full' }, [freeRegionOf])

  // WHERE THE CANVAS'S OWN CONTROLS ANCHOR (user 2026-09-12, opt-in and off
  // by default). `regionOf` is already this app's answer to "what is left of
  // the canvas once pins and desks have taken their bite" - the camera, the
  // switchboard fit and the zoom origin all read it - so this reuses it
  // rather than deriving a second, quietly different rectangle.
  //
  // The dependencies ARE the region's own inputs: the measured viewport (a
  // ResizeObserver on the element, so app layout changes count too) and the
  // pinned windows and modal surfaces. That is what keeps the controls
  // following a pin as it is dragged, and `regionOf`'s cache means a repeat
  // call inside one glide costs nothing.
  const anchorPref = useCanvasAnchor()
  // ⚠ NOT `regionOf`, AND THE DIFFERENCE IS DELIBERATE (perf-review, 2026-09-12).
  // `regionOf` feeds the CAMERA, and it reads persisted pin geometry, which is
  // committed at pointer-up. That is right for a camera: it must not chase a
  // window the user is still dragging. It is wrong here, because these
  // controls are being placed relative to what the user can SEE right now —
  // with the persisted rect, dragging a desk from 400 to 600 wide left the
  // controls anchored at the old edge until the gesture ended.
  //
  // So: the same `clearRegion`, over the LIVE registry instead. `PinWindow`
  // publishes its clamped rect through `usePinSurface(slug, pin.id, rect,
  // false)` on every move, and modals publish theirs with `modal: true`; both
  // bound the canvas, so both are obstacles here.
  //
  // ⚠ AND NEVER BOTH COPIES OF ONE WINDOW. A persisted pin is only added when
  // its window has not registered a live rect yet — the first paint, before
  // any surface has mounted — because counting a desk twice at two different
  // sizes would carve the canvas up with a rectangle that is not on screen.
  const anchorObstacles = useMemo(() => {
    if (isMobile) return []
    const live = modalSurfaces.filter(p => p.org === slug)
    const registered = new Set(live.filter(p => !p.modal).map(p => pinSnapId(p)))
    // the persisted fallback is clamped like the window PinLayer draws
    const size = viewportSize.w > 0 && viewportSize.h > 0 ? viewportSize : null
    return [...live.map(p => p.rect),
      ...pins.filter(p => !registered.has(p.id)).map(p => clampRect(p.rect, size))]
  }, [pins, modalSurfaces, slug, viewportSize])
  const freeAnchor = useMemo(() => {
    if (!anchorPref.enabled || isMobile) return null
    if (!(viewportSize.w > 0 && viewportSize.h > 0)) return null
    const box = { x: 0, y: 0, w: viewportSize.w, h: viewportSize.h }
    return freeInsets(clearRegion(box, anchorObstacles), { w: viewportSize.w, h: viewportSize.h })
  }, [anchorPref.enabled, viewportSize, anchorObstacles])

  const zoomHudRef = useRef<HTMLDivElement>(null)
  const [zoomHudRect, setZoomHudRect] = useState<EJRect | null>(null)
  // the rect last handed to state: an unchanged measure schedules nothing,
  // so a re-run of this layout effect can never feed a nested update loop
  const zoomHudLast = useRef<string>('null')
  useLayoutEffect(() => {
    const hud = zoomHudRef.current, vp = viewportRef.current
    if (!hud || !vp) return
    const measure = () => {
      const h = hud.getBoundingClientRect(), v = vp.getBoundingClientRect()
      const next = h.width && h.height
        ? { x0: h.left - v.left, y0: h.top - v.top, x1: h.right - v.left, y1: h.bottom - v.top } : null
      const key = JSON.stringify(next)
      if (key === zoomHudLast.current) return
      zoomHudLast.current = key
      setZoomHudRect(next)
    }
    measure()
    const observer = new ResizeObserver(measure)
    observer.observe(hud)
    return () => observer.disconnect()
  }, [freeAnchor, viewportSize, isMobile])

  // the HUD ± buttons zoom about the FREE CANVAS CENTER — when pinned windows
  // bound the usable canvas, anchor on the center of the available bounded
  // rectangle (clearRegion), falling back to the whole viewport center when
  // unobstructed or blocked
  // Zoom floor. Row keeps 0.24. A circular chart grows with the org, so its
  // floor follows the chart's size: always far enough out to fit all of it.
  const minZoomRef = useRef<() => number>(() => 0.24)
  minZoomRef.current = () => {
    if (chartLayout !== 'circular' || compactRef.current) return 0.24
    const vp = viewportRef.current?.getBoundingClientRect()
    if (!vp || !vp.width || !vp.height) return 0.24
    let minX = Infinity, minY = Infinity, maxX = -Infinity, maxY = -Infinity
    for (const p of targetRef.current.values()) {
      minX = Math.min(minX, p.x); minY = Math.min(minY, p.y)
      maxX = Math.max(maxX, p.x + NODE_W + 40); maxY = Math.max(maxY, p.y + NODE_H + 40)
    }
    if (!isFinite(minX)) return 0.24
    const fit = Math.min(vp.width / (maxX - minX + 120), vp.height / (maxY - minY + 170))
    return Math.max(1e-4, Math.min(0.24, fit * 0.7))
  }
  const zoomStep = useCallback((factor: number) => {
    const vp = viewportRef.current?.getBoundingClientRect()
    const v = viewRef.current
    const lim = compactRef.current ? { min: 0.3, max: 1.6 } : { min: minZoomRef.current(), max: Z_MAX }
    const z = Math.min(lim.max, Math.max(lim.min, v.z * factor))
    if (!vp || z === v.z) return
    const reg = regionOf(vp)
    const r = reg.status !== 'blocked' && reg.rect.w > 0 && reg.rect.h > 0
      ? reg.rect : { x: 0, y: 0, w: vp.width, h: vp.height }
    const cx = r.x + r.w / 2, cy = r.y + r.h / 2
    const wx = (cx - v.x) / v.z, wy = (cy - v.y) / v.z
    animateTo({ x: cx - wx * z, y: cy - wy * z, z }, 220)
  }, [animateTo, regionOf])

  // the camera that FOCUSES `id` — the desk (or, for the eye, the
  // switchboard) filling the viewport. Split from `centerOn` (D-228) so the
  // startup path can land there without a glide: the switchboard an org
  // opens on is the same switchboard the HUD eye button reaches, by
  // construction, because both ask this one function.

  /** The eye cell's WORLD width for a given region — ONE definition, shared by
   *  the camera, the eye-focus gate and the render, because they disagreeing
   *  is precisely the bug below.
   *
   *  ⚠ THE `USER_W` FLOOR IS WHY ASPECT ALONE IS NOT ENOUGH (browser probe
   *  §D, review 2026-09-05). In a region narrower than it is tall the
   *  aspect-derived width falls BELOW `USER_W` and is clamped up to it. The
   *  cell is then wider, relative to its height, than the region is — so a
   *  zoom chosen to fill the region's HEIGHT (as the old code did, height
   *  being the eye's only fit axis when it could always widen freely)
   *  overflows the region's WIDTH. Measured: an 811px-wide switchboard in a
   *  748px region, escaping 29px left and 31px right. The camera must
   *  therefore fit BOTH axes against this width. */
  const eyeWorldW = useCallback((r: { w: number; h: number } | null): number => {
    const h = r ? r.h - 48 : 0
    const raw = r && h > 0
      ? Math.round(USER_H * Math.max(1, r.w - 48) / h)
      : Math.round(USER_H * 16 / 9)
    return Math.max(raw, USER_W)
  }, [])

  const focusView = useCallback((id: string, z: number | null = null): View | null => {
    const p = targetRef.current.get(id)
    const vp = viewportRef.current?.getBoundingClientRect()
    if (!p || !vp) return null
    // entirely covered by pins: there is nowhere to put the card, so keep the
    // camera exactly where it is rather than animating somewhere invisible.
    // The caller says so (`focusBlocked` below); returning null is the same
    // "no camera" answer this function already gives for an unknown id.
    const reg = regionOf(vp)
    if (reg.status === 'blocked') return null
    const r = reg.rect
    // click-to-focus fills the window with the card, small margin all round.
    // The EYE fits on BOTH AXES against `eyeWorldW` (w14aace89). It used to
    // fit by HEIGHT ONLY, which was correct while it could widen freely to the
    // screen's aspect ratio — but its width is floored at USER_W, so in a
    // region narrower than it is tall the cell is relatively wider than the
    // space and a height-derived zoom overflowed sideways (measured in a
    // browser: an 811px switchboard in a 748px region).
    // audit 2026-08-01 (found by the mobile sweep, but a live DESKTOP bug):
    // on short/narrow windows the fit-derived zoom lands BELOW Z_DESK — the
    // camera animates and no desk (or switchboard) ever opens, silently.
    // Floor the focus zoom at the desk threshold: overflowing the viewport
    // beats a focus gesture that cannot focus.
    // …fitted into the free region rather than the whole viewport. With no
    // pins `r` IS the viewport, so this is byte-for-byte the previous camera.
    const zz = z ?? Math.max(Z_DESK, id === USER
      // the eye fits on BOTH axes against its real cell width — see
      // `eyeWorldW`. Height alone overflowed a tall/narrow region.
      ? Math.min(Z_MAX, (r.h - 48) / USER_H, (r.w - 48) / eyeWorldW(r))
      : Math.min(Z_MAX, (Math.min(r.w, r.h) - 48) / NODE_H))
    return {
      x: r.x + r.w / 2 - (p.x + NODE_W / 2) * zz,
      y: r.y + r.h / 2 - (p.y + NODE_H / 2) * zz,
      z: zz,
    }
  }, [eyeWorldW, regionOf])
  /** `onCanvas` is the ONE caller that means the canvas literally: the
   *  pinned window's own "Show on canvas" (user bug 2026-09-11). Every other
   *  jump stays generic and keeps preferring the open window. */
  const centerOn = useCallback((id: string, zoom: number | null = null,
    canvas = false) => {
    keyboardDestination.current = id
    const destination = mapRef.current.get(id)
    navigationDesks.current.record(slug, destination)
    if (destination?.tier && destination.kind !== 'project' && !destination.isBearerOf
        && destination.state !== 'draft') agentFocusHistory(slug).record(id)
    // ⚠ ONLY A NUMBER IS A ZOOM, AND ONLY `true` MEANS THE CANVAS. An agent
    // link calls its handler as `onFocus(id, event)` (pins.tsx tells a pointer
    // from a keyboard activation), and a surface that hands centerOn over
    // whole as that handler delivers the CLICK EVENT as `z`: a NaN camera, the
    // desk closes, the camera never moves, and the sticky focus intent below
    // then fights every later drag. The project desk's Slots, Listeners, Dead
    // letters and inbox Listeners tables all did (user bug 2026-10-19
    // 21:17:25Z; projectlinkjump.test.tsx); mail.tsx's sender links met it
    // first and wrap their handler. TypeScript cannot see it (see mail.tsx),
    // so the one focus path takes nothing else on trust.
    const z = typeof zoom === 'number' && Number.isFinite(zoom) ? zoom : null
    const onCanvas = canvas === true
    // ⚠ THE ONE FOCUS PATH, WHILE THE ATTENTION VIEW IS PRESENTED (user
    // 2026-09-29: "clicking any agent link or any action that focuses an agent
    // while attention view is open should open that agent's desk in the right
    // panel"). Every route that focuses an agent ends here — agent links, desk
    // jump cards, the shell's `focusAgent`, "Open owner" — so this one branch
    // is the whole rule: the agent becomes the Attention desk's selection
    // (AgentDeskPanel reads it), and neither the hidden camera nor a pinned
    // window moves. An agent this tree does not hold yet falls through to the
    // foreground lookup below, whose retry lands back here once it loads.
    // `onCanvas` is the explicit "Show on canvas" and is left alone.
    //
    // ⚠ AND WHILE THE ATTENTION DESK IS THE ONLY PLACE LEFT ON SCREEN (user 2026-11-12 16:57:30Z m6ac4fe1109a2:
    // "if the attention desk is popped out, and the main window with the canvas is closed, clicking an agent link
    // should open it in the attention desk the same way it does when attention view is open"). Closing the main
    // window with a panel popped out only HIDES it (`keepForPanels`); this canvas is still mounted and `worldHidden`
    // is false, so the jump below would move a camera nobody can see. When the native side says the main window is
    // not on screen (hidden, or minimized: mainwindow.ts) and this organization's Attention desk has a window of its
    // own, the desk takes the agent and its window comes forward (the click may have been in the popped-out queue).
    // With the main window on screen the canvas keeps the jump, as it always did.
    const attentionDeskOut = !worldHiddenRef.current && !mainWindowShown() ? detachedPanel('attention-desk', slug) : undefined
    if (!onCanvas && (worldHiddenRef.current || attentionDeskOut) && mapRef.current.has(id)
        && id !== USER && id !== DRAFT && id !== INBOX && id !== EXTERN
        && !id.startsWith('dog:')) {
      setAttentionLayout(slug, { agent: id })
      if (attentionDeskOut) revealSurface(attentionDeskOut)
      return
    }
    // A PINNED AGENT'S DESTINATION IS ITS WINDOW: it is already on screen, so
    // a jump raises it (the same `showPin` the switchboard tab calls) rather
    // than moving the camera. …unless the reader ASKED FOR THE CANVAS: then
    // the glide lands on the card, which shows the same live desk (4.6.1).
    if (!onCanvas && pinnedIdsRef.current.has(id)) {
      showPin(slug, id, vpSizeNow())
      return
    }
    // A detached desk is already the user's destination. Restore and focus
    // that window instead of moving the canvas to its placeholder or mounting
    // another copy. `onCanvas` remains the explicit canvas-only route.
    if (!onCanvas && revealExistingDesk(slug, mapRef.current.get(id))) return
    if (!onCanvas && mapRef.current.get(id)?.kind === 'project' && revealProjectDesk(id)) return
    const view = foregroundRef.current
    if (view && !mapRef.current.has(id) && id !== USER && id !== DRAFT && id !== INBOX
        && id !== EXTERN && !id.startsWith('dog:')) {
      if (view.missing.includes(id)) toast([`${id} is not in this organization`])
      else setPendingJump({ id, z, onCanvas })
      return
    }
    // a HIDDEN retiree (hide-retired setting) is revealed by ANY jump to it —
    // desk-nav chips, tray rows, mail sender links, the retired-list token —
    // then the glide lands once the re-layout gives it a position. Archived
    // ancestors hidden with it are revealed too, or the card would have no
    // column to appear in. Same two-frame retry as the pile-front case below.
    if (prunedRef.current.has(id)) {
      const add: string[] = []
      let cur: string | undefined = id
      while (cur && prunedRef.current.has(cur)) {
        add.push(cur)
        cur = mapRef.current.get(cur)?.parent ?? undefined
      }
      setShownRetired((s) => new Set([...s, ...add]))
      requestAnimationFrame(() => requestAnimationFrame(() =>
        centerRef.current?.(id, z, onCanvas)))
      return
    }
    // a member folded away by a collapsed subtree is revealed the same way,
    // by an EXPLICIT jump only: unfold every collapsed ancestor over it so
    // the glide has a card to land on. Attention on a hidden member never
    // reaches here — it only lights the collapsed node's aura (spec).
    if (collapsedPrunedRef.current.has(id)) {
      const folded = getCollapsedSubtrees(slug)
      const over: string[] = []
      let cur: string | null | undefined = mapRef.current.get(id)?.parent
      while (cur && (folded.has(cur) || collapsedPrunedRef.current.has(cur))) {
        if (folded.has(cur)) over.push(cur)
        cur = mapRef.current.get(cur)?.parent
      }
      expandCollapsedSubtrees(slug, over)
      requestAnimationFrame(() => requestAnimationFrame(() =>
        centerRef.current?.(id, z, onCanvas)))
      return
    }
    // focusing a BURIED pile member brings it to the front first (user spec
    // 2026-08-05), then finishes the glide once the re-layout gives it a
    // position (two frames: state commit, then layout)
    const pile = pileOfRef.current.get(id)
    if (pile && pile.front !== id) {
      setFront(pile.key, id)
      requestAnimationFrame(() => requestAnimationFrame(() =>
        centerRef.current?.(id, z, onCanvas)))
      return
    }
    const to = focusView(id, z)
    // no room to focus (the pinned windows leave no free region): the camera
    // stays put, silently — the user asked for that popup to go (2026-10-02)
    if (!to) return
    // THE READABLE-DESK MINIMUM IS KEPT, NOT NEGOTIATED. focusView floors the
    // zoom at Z_DESK on purpose (audit 2026-08-01: overflowing beats a focus
    // gesture that cannot focus), so a cramped region does not silently
    // produce an unreadable desk — it produces a readable one that overflows
    // the free space. That is a deliberate trade the user cannot see from the
    // result alone, so name the cause once, here.
    const vpNow = viewportRef.current?.getBoundingClientRect()
    if (vpNow) {
      const reg = regionOf(vpNow)
      if (reg.status === 'reduced'
        && fitZoom(reg.rect, NODE_W, NODE_H, 48) < Z_DESK) {
        toast(['the pinned windows leave too little room for a full desk — '
          + 'showing it at readable size, overflowing behind them'])
      }
    }
    animateTo(to)
    // the focus STICKS: claim the camera back from `animateTo`, as `fitAll`
    // does for the whole org. After the glide starts, never before.
    camIntent.current = { kind: 'focus', id, z, onCanvas }
  }, [animateTo, focusView, regionOf, setFront, toast, revealProjectDesk, slug])

  /** the pinned window's "Show on canvas": navigate the CANVAS to the agent
   *  and leave the window open (user bug 2026-09-11 - it used to raise the
   *  window it was invoked from, which is where the reader already was). */
  const showOnCanvas = useCallback((id: string) => { centerOn(id, null, true) },
    [centerOn])
  useEffect(() => {
    if (!pendingJump) return
    if (map.has(pendingJump.id)) {
      const { id, z, onCanvas } = pendingJump
      setPendingJump(null)
      requestAnimationFrame(() => centerRef.current?.(id, z, onCanvas))
    } else if (tree.foreground?.present.includes(pendingJump.id)) {
      // carried only as a prior generation on the lineage axis
      toast([`${pendingJump.id} has no card on the canvas`])
      setPendingJump(null)
    } else if (tree.foreground?.missing.includes(pendingJump.id)) {
      toast([`${pendingJump.id} is not in this organization`])
      setPendingJump(null)
    } else if (!tree.foreground) {
      // a complete tree without it is authoritative
      setPendingJump(null)
    }
  }, [pendingJump, map, tree.foreground, toast])

  // Re-aim an ALREADY FOCUSED target after the canvas changed under it.
  // NOT `centerOn`: a refit is not a focus gesture, so it reveals no hidden
  // retiree, re-fronts no pile, raises no pin and repeats none of centerOn's
  // toasts (a window drag fires this many times a second).
  const refocus = useCallback((id: string, z: number | null,
    onCanvas = false) => {
    // a STALE intent - target retired, hidden, or now a pinned window - is
    // dropped rather than fired at forever. A card the reader deliberately
    // showed ON THE CANVAS is not stale just because it is also pinned.
    if (!targetRef.current.has(id) || hiddenRef.current.has(id)
      || (!onCanvas && pinnedIdsRef.current.has(id))) {
      camIntent.current = null
      return
    }
    const to = focusView(id, z)
    // pins cover everything: hold still but KEEP the intent, so moving a
    // window off again re-fits
    if (!to) return
    animateTo(to, 320)     // the same glide length the whole-org refit uses
    camIntent.current = { kind: 'focus', id, z, onCanvas }
  }, [animateTo, focusView])
  const centerRef = useRef<typeof centerOn | null>(null)
  centerRef.current = centerOn

  // ---- canonical references, wherever the canvas renders prose
  //
  // The canvas is the one surface that can reach all four destinations: it
  // holds the mail router, the document reader and the camera, and the shell
  // above it owns the docket. So `handles` is full here — except for `item`,
  // which follows `onWorkItem` the way it does everywhere else, because the
  // docket is not ours to open if nobody handed us the route.
  //
  // ⚠ NO ITEM OR DOCUMENT INDEX. The canvas holds neither list; the docket
  // states an item it does not have and the reader reports a document it
  // cannot fetch. Agents and node mailboxes it CAN answer for, from `map`.
  //
  // ⚠ `centerRef`, NOT `centerOn`. The camera takes (id, zoom) and reads
  // `zoom ?? fit`, so anything non-null in the second argument becomes the
  // zoom; every route here passes exactly one.
  const onWorkItemRef = useRef(onWorkItem); onWorkItemRef.current = onWorkItem
  const hasWorkItemRoute = Boolean(onWorkItem)
  const canvasRefOpenItem = useMemo(() => hasWorkItemRoute ? (s: string) => onWorkItemRef.current?.(s) : undefined, [hasWorkItemRoute])
  const canvasRefFocusAgent = useCallback((id: string) => { centerRef.current?.(id) }, [])
  const canvasRefOpenMail = useCallback((r: TypedRef) => { openMailRef.current?.(mailRefTarget(r)) }, [])
  const canvasRefTierOf = useCallback((id: string) => {
    const n = mapRef.current.get(id)
    return n?.kind === 'project' ? 'project' : n?.tier
  }, [])
  const canvasRefs = useRefRoutes(slug, map, {
    onOpenItem: canvasRefOpenItem,
    onFocusAgent: canvasRefFocusAgent,
    onOpenDoc: openDocView,
    onOpenMail: canvasRefOpenMail,
    // the canvas is not AT any agent, so every name here is somewhere to
    // go; it can say what each one is running
    tierOf: canvasRefTierOf,
    view: tree.foreground,
  })
  // A PROJECT'S DESK wherever a desk surface shows a project: a pinned window
  // and the Attention desk panel draw this one, with the canvas's own gear,
  // pop-out and routes (user 2026-10-18 14:36Z: "projects should show the
  // project desk"), never the agent desk.
  const projectDeskOf = (n: CanvasNode) => <ProjectDesk bare node={n} slug={slug} tree={tree} map={map} op={op} toast={toast}
    refs={canvasRefs} onJump={centerOn} onConfig={() => toggleConfig(n.id)} onOpenDoc={openDocView}
    onPopout={() => openProjectDesk(n.id, true)}
    onDismiss={hideRetired && n.state === 'archived' && shownRetired.has(n.id) ? () => dismissRetiredAgent(n.id) : undefined} />
  // WHAT AN ATTENTION DESK DRAWS WITH, wherever it is (attention/deskwindows.tsx): a window of its own, a desk pin or
  // the floating desk (USER 2026-11-16 m8b8870396e4b, "convert in place"). Desktop only, like pins and windows.
  const attentionPanel: AttentionPanelProps | undefined = isMobile ? undefined : { slug, tree, op, toast, map, posOf,
    deskExtras: { compactAt: tree.compact_at, maxTop: tree.max_top_grant ?? 1000, pxc: pxPerCredit,
      onMailLink: openMail, onWorkLink: openWork, onOpenDoc: openDocView, onJump: centerOn },
    projectDesk: projectDeskOf }
  // (each reader's own copy of these routes is made where it is rendered:
  // a reference to anything but a document closes that reader if centred)

  useEffect(() => {
    if (!focusAgent) return
    if (focusAgentDesk && pinnedIdsRef.current.has(focusAgent)) {
      showPin(slug, focusAgent, vpSizeNow()); onFocusAgentHandled?.(); return
    }
    if (focusAgentDesk && revealExistingDesk(slug, mapRef.current.get(focusAgent))) {
      onFocusAgentHandled?.(); return
    }
    if (hidden.has(focusAgent)) {
      const par = map.get(focusAgent)?.parent
      const node = map.get(focusAgent)
      if (par && node) {
        setFront(par + (node.state === 'archived' ? '|a' : '|c'), focusAgent)
      }
    }
    // the phone-sized sheet is a canvas surface: with the Attention view
    // presented, the focus goes through `centerOn`'s Attention branch instead
    if (sheetGate() && !worldHiddenRef.current) {
      setSheetId(focusAgent)
    } else {
      centerOn(focusAgent)
    }
    onFocusAgentHandled?.()
  }, [focusAgent, focusAgentDesk, slug, map, hidden, setFront, centerOn, onFocusAgentHandled])

  // a REAL fit: the camera that puts the whole org inside the actual viewport
  const fitView = useCallback((): View | null => {
    const vp = viewportRef.current?.getBoundingClientRect()
    if (!vp) return null
    let minX = Infinity, minY = Infinity, maxX = 0, maxY = 0
    for (const p of targetRef.current.values()) {
      minX = Math.min(minX, p.x); minY = Math.min(minY, p.y)
      maxX = Math.max(maxX, p.x + NODE_W + 40); maxY = Math.max(maxY, p.y + NODE_H + 40)
    }
    // same free region as focusView (w14aace89) — one region, every command
    const reg = regionOf(vp)
    if (reg.status === 'blocked') return null
    const r = reg.rect
    if (!isFinite(minX)) return null
    // extra top margin: the eye's infinite bar fades 110px above its card.
    // №23: NO zero-clamp — past ~64 leaf columns the leftmost nodes go
    // negative (the eye is pinned at x=6000) and a clamp silently cut them
    // out of "fit all"
    minX -= 60; minY -= 130
    const z = Math.min(1.3, Math.max(minZoomRef.current(),
      Math.min((r.w - 48) / (maxX - minX), (r.h - 48) / (maxY - minY))))
    return {
      x: r.x + (r.w - (maxX - minX) * z) / 2 - minX * z,
      y: r.y + (r.h - (maxY - minY) * z) / 2 - minY * z,
      z,
    }
  }, [regionOf])
  const fitAll = useCallback((animate = true, ms = 320) => {
    const to = fitView()
    // nothing to fit, or the pinned windows leave no free region: stay put,
    // silently, like centerOn
    if (!to) return
    if (animate) animateTo(to, ms)
    else { cancelGlide(false); viewRef.current = to; setView(to) }
    camIntent.current = { kind: 'org' }
  }, [animateTo, cancelGlide, fitView])
  // mobile zoom range (spec §5.1): compact retires Z_DESK — the map never
  // reaches desk zoom, so the camera-derived focusId never fires and the
  // sheet is the only desk. Desktop keeps [0.24, Z_MAX] untouched.
  const zLim = () => compactRef.current
    ? { min: 0.3, max: 1.6 } : { min: minZoomRef.current(), max: Z_MAX }
  // mobile spec §2-⑦: nothing re-ran on resize — on rotate the camera math
  // targeted the old rect forever. Mobile-only: re-render on any resize and
  // re-fit the camera once it settles (visualViewport covers the iOS soft
  // keyboard, where window.resize never fires).
  useEffect(() => {
    if (!isMobile) return
    let t: ReturnType<typeof setTimeout> | null = null
    const onR = () => {
      setVpTick((v) => v + 1)
      if (t) clearTimeout(t)
      t = setTimeout(() => { fitAll(false) }, 250)
    }
    window.addEventListener('resize', onR)
    window.visualViewport?.addEventListener('resize', onR)
    return () => {
      if (t) clearTimeout(t)
      window.removeEventListener('resize', onR)
      window.visualViewport?.removeEventListener('resize', onR)
    }
  }, [fitAll])
  // sub-panels reset whenever the sheet's subject changes or it closes
  useEffect(() => { setSheetDogs(false); setHireOpen(false) }, [sheetId])
  // the hardware/gesture BACK closes the sheet before leaving the org (spec
  // §5.2): opening pushes a history entry; back pops it and closes; closing
  // via ✕ consumes the entry so the next back doesn't no-op visibly
  useEffect(() => {
    if (!sheetId || !isMobile) return
    window.history.pushState({ sheet: sheetId }, '')
    const onPop = () => setSheetId(null)
    window.addEventListener('popstate', onPop)
    return () => {
      window.removeEventListener('popstate', onPop)
      const st: unknown = window.history.state
      if (st && typeof st === 'object' && (st as { sheet?: string }).sheet === sheetId) {
        window.history.back()
      }
    }
  }, [sheetId])
  // opening an org (D-228): where the camera lands, and whether it glides.
  //   'org'          the whole tree           — the historical default
  //   'switchboard'  the eye's desk           — same camera the HUD eye reaches
  //   'remember'     wherever it was last     — restored exactly, never a glide
  // The glide ("wake on the eye, then drift") is the zoom toggle's business
  // for the first two. 'remember' consults it never: a saved camera comes
  // back as-is, and an org this browser has NO camera for — a new org, or
  // the first open since the setting existed — plays the intro once anyway,
  // because there is nothing to restore and the drift is how the org shows
  // its shape. Wheel and drag both cancel the shared camera animation, so
  // the intro is interruptible at any moment. Keyed on the LOADED org's slug
  // — switching orgs keeps this component mounted, so a mount-only intro
  // left the camera wherever the previous org parked it and the drift ran
  // from way off-tree.
  useEffect(() => {
    const vp = viewportRef.current?.getBoundingClientRect()
    const eye = targetRef.current.get(USER)
    if (!vp || !eye) { fitAll(false); return }
    const mode = startView()
    camIntent.current = null
    // an org SWITCH restores the org's saved camera whatever the start-view
    // mode; only the session's first org keeps the configured intro (an org
    // with no saved camera still introduces itself below, as in 'remember')
    if (firstCanvasSlug === null) firstCanvasSlug = tree.slug
    else if (firstCanvasSlug !== tree.slug) leftFirstOrg = true
    const saved = mode === 'remember' || leftFirstOrg ? savedView(tree.slug) : null
    if (saved) {
      cancelGlide(false)
      viewRef.current = saved
      setView(saved)
      return
    }
    // the switchboard is a desk, and compact never reaches desk zoom (§5.1:
    // the sheet is the only desk there) — so on a phone it opens on the org
    const swb = mode === 'switchboard' && !compactRef.current
      ? focusView(USER) : null
    const dest = swb ?? fitView()
    if (!dest) return
    // the intent records where the camera ACTUALLY went, hence `swb` rather
    // than the mode: a switchboard focus refused by pins fell back to the fit
    const intent: CamIntent = swb ? { kind: 'focus', id: USER, z: null } : { kind: 'org' }
    camIntent.current = intent
    if (mode !== 'remember' && !startZoomOn()) {
      cancelGlide(false)
      viewRef.current = dest
      setView(dest)
      return
    }
    const z0 = 1.6                       // close, but under the desk threshold
    const v0 = {
      x: vp.width / 2 - (eye.x + USER_W / 2) * z0,
      y: vp.height / 2 - (eye.y + USER_H / 2) * z0,
      z: z0,
    }
    // write the ref FIRST: the rAF'd glide reads viewRef for its start frame,
    // and if it fires before React commits setView the drift would launch
    // from the stale camera instead of the eye
    cancelGlide(false)
    viewRef.current = v0
    setView(v0)
    const raf = requestAnimationFrame(() => {
      animateTo(dest, 1700); camIntent.current = intent
      // USER 2026-10-31 mde9aed4fbe59: the follow effect drops a change while no intent is set, and none is until this frame. A pinned
      // window that registered in between (the modal windows register in an effect of the mount commit, the window itself may also
      // have been sized since) is therefore not in `dest`, and nothing would refit once the glide lands. Re-aim the same glide at the
      // fit of NOW; an unchanged geometry yields the same camera and changes nothing.
      const fresh = intent.kind === 'org' ? fitView() : null
      if (fresh && (Math.abs(fresh.x - dest.x) > 0.5 || Math.abs(fresh.y - dest.y) > 0.5 || Math.abs(fresh.z - dest.z) > 0.001)) {
        animateTo(fresh, 1700); camIntent.current = intent
      }
    })
    return () => cancelAnimationFrame(raf)
  }, [tree.slug])   // eslint-disable-line react-hooks/exhaustive-deps

  // A late inbox/roster payload can move the whole tree after its opening
  // fit. Restored modal pins register after the opening camera effect too.
  // Keep the REQUESTED camera honoured as layout, pins or viewport change;
  // manual pan/zoom relinquishes that intent, and focusing something else
  // retargets it.
  useEffect(() => {
    // THE AVAILABLE CANVAS: the viewport box (a ResizeObserver on the
    // ELEMENT, so app layout changes count, not just window.resize) plus the
    // pinned windows and modals that eat into it. These are exactly
    // `regionOf`'s inputs, so this changes when the free region can have.
    // (the stored rects, unclamped: with the size in the key they still change
    // whenever the clamped ones can)
    // (pins count only while the camera fits around them: off, a pin change is no change of the camera's canvas)
    const canvas = `${viewportSize.w}:${viewportSize.h}` + (fitPins ? '|pins:' + pinRectsKey() : '')
    // ...plus the org's own extent, the other half of a whole-org fit
    const whole = canvas + '|nodes:' + [...target]
      .map(([id, p]) => `${id}:${p.x}:${p.y}`).join('|')
    const previous = fitGeometry.current
    fitGeometry.current = { slug: tree.slug, canvas, whole, fitPins }
    const intent = camIntent.current
    if (!previous || previous.slug !== tree.slug || !intent) return
    // toggling "Fit the view around pinned windows" alone moves nothing: the next camera command follows it
    if (previous.fitPins !== fitPins) return
    if (intent.kind === 'org') {
      if (previous.whole !== whole) fitAll()
      return
    }
    // A FOCUSED DESK RIDES THE AVAILABLE CANVAS, NOT THE TREE: its size is
    // fixed, so only the space it is fitted INTO can un-fit it. Keying this
    // on the tree too would let any unrelated update move the camera while
    // the user reads (measured: 524px on a hire three branches away). A
    // focused card that MOVES is already handled by the per-frame spring
    // follow (No25), which translates the camera with it.
    // ⚠ the `isMobile` half is INERT in this build - `mobile.tsx` exports
    // `isMobile = false` outright - and is kept only so that restoring it
    // does not set this follow fighting the rotate refit above. It guards
    // nothing today; do not read it as a tested branch.
    if (isMobile || previous.canvas === canvas) return
    refocus(intent.id, intent.z, intent.onCanvas)
  }, [target, tree.slug, viewportSize.w, viewportSize.h, pins, modalSurfaces, isMobile, fitAll, refocus, fitPins])

  // …and the camera is REMEMBERED (D-228), whatever the startup mode: the
  // position is saved in every mode so that switching to 'remember' later
  // finds one, rather than treating a long-lived org as brand new. Debounced,
  // because a pan or a glide writes the view every frame — so a glide in
  // flight never lands a mid-air frame; the write happens once the camera
  // has held still. The pending write is landed — not dropped — when the org
  // changes underneath it (that is the previous org's "where I left off")
  // and on pagehide (a closed tab is exactly the case the setting exists
  // for).
  // ⚠ reads `viewRef`, not `view`: on an org switch the intro effect above
  // has already re-aimed the ref for the NEW slug in this same commit, while
  // the `view` state still holds the OLD org's camera for one render.
  // ⚠ NO FLUSH ON UNMOUNT. It looked free, and it was the bug the browser
  // probe caught: under StrictMode's dev double-mount the cleanup ran
  // between the intro effect's two runs, wrote the eye-park frame under the
  // slug, and the second run "restored" it — an org that never glided. The
  // last 250ms before a deliberate leave is not worth a write that can race
  // the intro; pagehide covers the case that matters.
  // ⚠ THE CAMERA BELONGS TO `tree.slug`, NEVER TO THE `slug` PROP (user bug:
  // "switching between organizations does not preserve each org's canvas
  // state"). They disagree for as long as an org switch takes to load: App
  // commits the new slug at once and swaps `tree` only when its fetch
  // resolves — MEASURED at 11-38 s on a loaded org — and this component is
  // not keyed by slug, so it stays mounted showing the OLD org's canvas
  // under the NEW org's slug. Keyed on the prop, the 250 ms debounce fired
  // inside that window and wrote the org the user had just LEFT over
  // `orgtree-view-<the org being opened>`; the intro effect (keyed on
  // `tree.slug`) then "restored" that, so the opened org arrived at the
  // previous org's camera and its own saved position was gone for good —
  // three orgs in a row collapsed onto one camera. `view`, `viewRef` and the
  // intro effect are all in step with `tree.slug`, so that is the only slug
  // this camera was ever taken in. Same guard the draft/eyemin/pile/pin
  // sweeps above already carry, spelled as a key rather than a bail-out
  // because a pan DURING the mismatched window is still real state the org
  // on screen must keep.
  const savedSlug = tree.slug
  const savedSlugRef = useRef(savedSlug)
  savedSlugRef.current = savedSlug
  const saveRef = useRef<{ slug: string; view: View; t: ReturnType<typeof setTimeout> } | null>(null)
  const flushSave = useCallback(() => {
    const p = saveRef.current
    if (p) {
      clearTimeout(p.t)
      saveRef.current = null
      saveView(p.slug, wheelBusyRef.current ? viewRef.current : p.view)
    } else if (wheelBusyRef.current) {
      saveView(savedSlugRef.current, viewRef.current)
    }
  }, [])
  useEffect(() => {
    const p = saveRef.current
    if (p && p.slug !== savedSlug) flushSave()
    else if (p) clearTimeout(p.t)
    const v = viewRef.current
    saveRef.current = {
      slug: savedSlug, view: v,
      t: setTimeout(() => { saveRef.current = null; saveView(savedSlug, v) }, 250),
    }
  }, [view, savedSlug, flushSave])
  useEffect(() => {
    window.addEventListener('pagehide', flushSave)
    return () => window.removeEventListener('pagehide', flushSave)
  }, [flushSave])

  useEffect(() => {
    const el = viewportRef.current
    if (!el) return
    const onWheel = (e: WheelEvent) => {
      // wheel inside a modal always scrolls the modal. Inside a desk it NEVER
      // zooms (user ruling, reversing the earlier fall-through-to-zoom): the
      // wheel is scroll-only there, even when nothing can scroll — zoom by
      // moving the cursor off the desk first.
      // (native listener — it fires before React's delegated handlers, so
      // component-level stopPropagation can't guard it)
      if ((e.target as Element | null)?.closest?.('.overlay')) return
      if ((e.target as Element | null)?.closest?.('.desk-over')) return
      // the agents tray is a real scroll container (.tray, overflow-y:auto) —
      // same carve-out as .overlay/.desk-over, or this native listener (fires
      // ahead of React, so a component-level stopPropagation can't reach it)
      // preventDefaults every wheel over it and the canvas zooms instead of
      // the list scrolling
      if ((e.target as Element | null)?.closest?.('.tray')) return
      // a PINNED desk window (pins.tsx) renders `bare`, i.e. WITHOUT
      // .desk-over — so it needs its own carve-out here or scrolling its
      // chat zooms the canvas underneath it
      if ((e.target as Element | null)?.closest?.('.pinwin')) return
      // an app panel pinned to the window sits in the same pin layer, outside
      // any .overlay: its title bar and frame scroll nothing and zoom nothing
      if ((e.target as Element | null)?.closest?.('.custom-app-window')) return
      if ((e.target as Element | null)?.closest?.('.popout-recovery')) return
      e.preventDefault()
      camIntent.current = null
      const wasGlide = animBusyRef.current
      if (wasGlide) cancelGlide(false)
      const v = viewRef.current
      const factor = Math.exp(-e.deltaY * 0.0012)
      const z = Math.min(Z_MAX, Math.max(minZoomRef.current(), v.z * factor))
      const r = el.getBoundingClientRect()
      const mx = e.clientX - r.left, my = e.clientY - r.top
      const wx = (mx - v.x) / v.z, wy = (my - v.y) / v.z
      const nv = { x: mx - wx * z, y: my - wy * z, z }
      if (nv.x === v.x && nv.y === v.y && nv.z === v.z) {
        if (wasGlide) setView(v)
        return
      }
      noteStallZoom(v.z, nv.z)
      // zooming MID-DRAG: keep the pan's origin agreeing with the camera this
      // zoom just wrote, or the next pointermove reverts it — see the camera
      // invariant above rebasePan. This is the doorway the user's bug came in.
      rebasePan(nv)
      // synchronous ref coherence, same reason as the pinch path below: several
      // wheel events can land inside one commit, and each must zoom off the
      // LAST write rather than the last render or the notches cancel out
      viewRef.current = nv
      // Drive wheel bursts straight on .space / background / WebGL wires so a
      // rapid zoom-out burst does not cascade --invz style recalcs or CardFace
      // fitAll() layouts on every notch; commit immediately when leaving a desk
      // or crossing Z_MINI, and settle 110ms after the last notch.
      applyGlideDom(nv)
      const curZ = committedZoomRef.current
      const curLod = committedLodRef.current
      const nextLod: 'mini' | 'norm' = nv.z < Z_MINI ? 'mini' : 'norm'
      const leavingDesk = curZ >= Z_DESK && nv.z < Z_DESK
      const crossingMini = nextLod !== curLod
      const miniExpand = curLod === 'mini' && nextLod === 'mini' && nv.z < curZ * 0.7
      if (wasGlide || leavingDesk || crossingMini || miniExpand) {
        if (wheelTimerRef.current !== null) {
          clearTimeout(wheelTimerRef.current)
          wheelTimerRef.current = null
        }
        wheelBusyRef.current = false
        committedZoomRef.current = nv.z
        committedLodRef.current = nextLod
        setView(nv)
      } else {
        wheelBusyRef.current = true
        if (wheelTimerRef.current !== null) clearTimeout(wheelTimerRef.current)
        wheelTimerRef.current = setTimeout(() => {
          wheelTimerRef.current = null
          if (!wheelBusyRef.current) return
          wheelBusyRef.current = false
          setView(viewRef.current)
          if (focusRef.current || hireDeskRef.current) wakeSprings()
        }, 110)
      }
    }
    el.addEventListener('wheel', onWheel, { passive: false })
    return () => el.removeEventListener('wheel', onWheel)
  }, [rebasePan, cancelGlide, applyGlideDom, wakeSprings])   // stable (useCallback) — the listener still attaches once

  const toWorld = (e: { clientX: number; clientY: number }): Pt => {
    const r = viewportRef.current!.getBoundingClientRect()
    const v = viewRef.current
    return { x: (e.clientX - r.left - v.x) / v.z, y: (e.clientY - r.top - v.y) / v.z }
  }

  // background pan (+ mobile pinch/tap — desktop keeps the exact old path)
  type PanPointerEvent = Pick<PointerEvent, 'button' | 'pointerId' | 'clientX' | 'clientY' | 'target' | 'type'>
  const onPointerDown = (e: PanPointerEvent, captureTarget: HTMLDivElement) => {
    if (e.button !== 0 && e.button !== 1) return
    camIntent.current = null
    cancelGlide(true)
    cancelWheel(true)
    if (isMobile) {
      pointersRef.current.set(e.pointerId, { x: e.clientX, y: e.clientY })
      if (pointersRef.current.size === 2) {
        // second finger: any pan/tap in flight ABORTS (spec §2-⑥c) and the
        // gesture becomes a pinch. The sentinel panRef keeps the follow off.
        const [a, b] = [...pointersRef.current.values()] as [Pt, Pt]
        pinchRef.current = { d0: Math.hypot(a.x - b.x, a.y - b.y), z0: viewRef.current.z }
        panRef.current = { sx: 0, sy: 0, lx: 0, ly: 0, ox: 0, oy: 0, moved: true }
        tapRef.current = null
        captureTarget.setPointerCapture(e.pointerId)
        return
      }
      // remember the touch for tap arbitration on release — cards take no
      // capture on mobile, so a finger landing on one can still pan (§2-⑤)
      tapRef.current = { x: e.clientX, y: e.clientY, t: performance.now(),
        target: e.target as Element }
    }
    eyePressRef.current = e.button === 0 && !isMobile && !!(e.target as Element).closest('.sq.user')
    // Unlike the portaled agent desk, a project desk lives under this
    // viewport. Pointer capture retargets its release/click here, so remember
    // the press target and send a stationary release through the same focus
    // route. A drag, selection, control or cancel must remain its own gesture.
    const target = e.target as Element
    const project = target.closest('.sq.project.desk')
    const projectId = project?.getAttribute('data-copy-agent-name')
    projectPressRef.current = e.button === 0 && !isMobile && projectId
      && !target.closest(PROJECT_DESK_PRESS)
      ? { id: projectId, doc: target.ownerDocument } : null
    panRef.current = { sx: e.clientX, sy: e.clientY, lx: e.clientX, ly: e.clientY,
      ox: viewRef.current.x, oy: viewRef.current.y, moved: false }
    captureTarget.setPointerCapture(e.pointerId)
  }
  const onPointerMove = (e: PanPointerEvent) => {
    if (middlePanPointer.current !== null && middlePanPointer.current !== e.pointerId) return
    if (isMobile && pointersRef.current.has(e.pointerId)) {
      pointersRef.current.set(e.pointerId, { x: e.clientX, y: e.clientY })
    }
    if (pinchRef.current) {
      if (pointersRef.current.size < 2) return
      const [a, b] = [...pointersRef.current.values()] as [Pt, Pt]
      const d = Math.hypot(a.x - b.x, a.y - b.y)
      const pin = pinchRef.current
      if (d <= 0 || pin.d0 <= 0) return
      const lim = zLim()
      const z = Math.min(lim.max, Math.max(lim.min, pin.z0 * (d / pin.d0)))
      const r = viewportRef.current?.getBoundingClientRect()
      if (!r) return
      const v = viewRef.current
      const mx = (a.x + b.x) / 2 - r.left, my = (a.y + b.y) / 2 - r.top
      const wx = (mx - v.x) / v.z, wy = (my - v.y) / v.z
      const nv = { x: mx - wx * z, y: my - wy * z, z }
      // synchronous ref coherence (§2-⑥b): several moves land per commit at
      // 120Hz, and each must compute from the LAST write, not the last render
      viewRef.current = nv
      if (wheelTimerRef.current !== null) {
        clearTimeout(wheelTimerRef.current)
        wheelTimerRef.current = null
      }
      wheelBusyRef.current = false
      setView(nv)
      return
    }
    const d = panRef.current
    if (!d) return
    const dx = e.clientX - d.sx, dy = e.clientY - d.sy
    // where the pointer is NOW — rebasePan needs it to work out how much of
    // the gesture is already spent when some other writer moves the camera
    d.lx = e.clientX; d.ly = e.clientY
    if (Math.abs(dx) + Math.abs(dy) > 3) d.moved = true
    if (d.moved) {
      const nv = { x: d.ox + dx, y: d.oy + dy, z: viewRef.current.z }
      viewRef.current = nv
      if (animBusyRef.current || wheelBusyRef.current) applyGlideDom(nv)
      if (wheelTimerRef.current !== null) {
        clearTimeout(wheelTimerRef.current)
        wheelTimerRef.current = null
      }
      wheelBusyRef.current = false
      setView(nv)
    }
  }
  const onPointerUp = (e?: PanPointerEvent) => {
    if (e && middlePanPointer.current !== null && middlePanPointer.current !== e.pointerId) return
    if (isMobile && e) {
      pointersRef.current.delete(e.pointerId)
      if (pinchRef.current) {
        if (pointersRef.current.size < 2) { pinchRef.current = null; panRef.current = null }
        return
      }
      // tap arbitration: a still finger that landed on a card opens it —
      // as the full-screen sheet under the D-123 gate, or the classic
      // zoom-to-desk glide on larger tablets. Interactive elements (buttons,
      // the mailbox tile, piles, chips) already handle their own clicks.
      const tap = tapRef.current
      tapRef.current = null
      if (tap && !panRef.current?.moved && e.type !== 'pointercancel'
          && performance.now() - tap.t < 600
          && !tap.target?.closest(
            'button, input, textarea, select, a, .wd-chip, .sq.orginbox, '
            + '.desk-over, .overlay, .cbar, .hsof, .doc-chips, .pile-stack, .popout-recovery')) {
        const w = toWorld({ clientX: tap.x, clientY: tap.y })
        let hit: string | null = null
        for (const [id] of targetRef.current) {
          if (id === DRAFT || id === INBOX || id.startsWith('dog:')) continue
          if (hiddenRef.current.has(id)) continue
          if (!mapRef.current.has(id)) continue
          const p = posOf(id)
          if (!p) continue
          const { w: cw, h: ch } = sizeOf(id)
          if (w.x >= p.x && w.x <= p.x + cw && w.y >= p.y && w.y <= p.y + ch) { hit = id; break }
        }
        if (hit === USER) {
          // compact hides the switchboard (§5.1) — the eye tap opens the
          // user inbox instead; tablets keep the zoom-in
          if (compactRef.current) onInbox?.()
          else centerOn(USER)
        } else if (hit && mapRef.current.get(hit)?.state !== 'draft') {
          if (sheetGate()) setSheetId(hit)
          else centerOn(hit)
        }
      }
    } else if (e && projectPressRef.current && panRef.current && !panRef.current.moved
        && Math.abs(e.clientX - panRef.current.sx) + Math.abs(e.clientY - panRef.current.sy) <= 3
        && e.type !== 'pointercancel' && !projectPressRef.current.doc.getSelection()?.toString()) {
      centerOn(projectPressRef.current.id)
    } else if (e && !isMobile && eyePressRef.current && !panRef.current?.moved
        && e.type !== 'pointercancel' && focusId !== USER) {
      // desktop click-to-focus on the eye. UserNode's own onPointerDown no
      // longer unconditionally stops propagation — a plain press there must
      // still be able to become a background pan (user bug 2026-09-03: "I
      // can drag for a fraction of a second, but my mouse lets go after only
      // a few pixels" — the eye sits centrally in the layout, a natural
      // place to grab to pan, and its old stopPropagation killed that
      // gesture before it ever reached this handler). But every pointerdown
      // here also calls setPointerCapture on the viewport, and once that
      // capture is live, UserNode's OWN onPointerUp — a descendant of the
      // now-capturing element — never fires again for this pointer: bubble
      // dispatch only walks up from the capturing element, not through it.
      // So a stationary click that lands on the eye has to be recognised
      // here instead, the same way mobile's tap arbitration above already
      // recognises one landing on any card — off `eyePressRef` (where the
      // gesture STARTED), not a world-position hit-test at release: this
      // path runs on every plain pointerup, including ones nowhere near the
      // eye, and geometry would also misfire the instant the eye's own
      // layout slot is reused by a pan that lands another node under the
      // release point.
      centerOn(USER)
    }
    // The flag describes where THIS gesture started, so it ends with the
    // gesture. It used to be written only in onPointerDown — and a press on
    // an agent card never gets there (startNodeDrag stops propagation), while
    // the card's release DOES bubble up to this handler. So one eye click left
    // `true` behind, and once the switchboard was zoomed away from (the
    // `focusId !== USER` guard above closes only while it is open), every
    // later agent click glided to the agent and then, from here, to the eye —
    // until a press on the empty canvas rewrote the flag. User bug 2026-09-07
    // 11:23Z: "clicking any agent focuses the switchboard; dragging the canvas
    // fixes it". eyepressleak.test.tsx.
    eyePressRef.current = false
    projectPressRef.current = null
    const wasPanning = panRef.current !== null
    panRef.current = null
    if (wasPanning && (focusRef.current || hireDeskRef.current)) wakeSprings()
    if (!animBusyRef.current && !worldHiddenRef.current) {
      const id = focusRef.current
      navigationDesks.current.record(slug, id ? mapRef.current.get(id) : undefined)
    }
  }

  // DeskHosts owns desks beside the viewport in React, then MovableSurface
  // portals their DOM into its slots. React capture on .viewport therefore
  // misses real desks. Native DOM capture covers every in-viewport surface,
  // including portals, and cannot reach a popped-out desk's separate document.
  const panHandlers = useRef({ down: onPointerDown, move: onPointerMove, up: onPointerUp })
  panHandlers.current = { down: onPointerDown, move: onPointerMove, up: onPointerUp }
  // A STILL middle click (USER 2026-11-17 11:37:36Z m7f02c0265e3f: "middle click always focuses an agent,
  // regardless of if youre hovering a button or something clickable on the agent, and double middle click
  // always fits the org"). The capture below already takes every middle press before a node's own buttons
  // or links see it, so the press target names the node. A pinned frame or app window sits above the
  // canvas: a single click there focuses nothing (coordinator me681aa8b7d8b); the double click still fits.
  const middlePress = useRef<Element | null>(null)
  const lastMiddleClick = useRef<{ t: number; x: number; y: number } | null>(null)
  const middleClickRef = useRef((_e: PointerEvent, _target: Element | null) => {})
  middleClickRef.current = (e, target) => {
    const now = Date.now(), last = lastMiddleClick.current
    if (last && now - last.t <= DOUBLE_MIDDLE_MS
        && Math.abs(e.clientX - last.x) + Math.abs(e.clientY - last.y) <= DOUBLE_MIDDLE_PX) {
      lastMiddleClick.current = null
      keyboardDestination.current = ''
      fitAll()
      return
    }
    lastMiddleClick.current = { t: now, x: e.clientX, y: e.clientY }
    if (!target || target.closest('.pinwin, .custom-app-window')) return
    const node = target.closest('.sq.user, [data-first-use-agent], .sq.project[data-copy-agent-name], .edge-jump[data-copy-agent-name]')
    const id = !node ? null : node.matches('.sq.user') ? USER
      : node.getAttribute('data-first-use-agent') ?? node.getAttribute('data-copy-agent-name')
    if (!id) return
    if (id !== USER && (!mapRef.current.has(id) || mapRef.current.get(id)?.state === 'draft')) return
    centerOn(id)
  }
  useLayoutEffect(() => {
    const el = viewportRef.current
    if (!el || worldHidden) return
    const down = (e: PointerEvent) => {
      if (e.button !== 1) return
      e.preventDefault(); e.stopPropagation()
      middlePanPointer.current = e.pointerId
      middlePress.current = e.target as Element | null
      panHandlers.current.down(e, el)
    }
    const move = (e: PointerEvent) => {
      if (middlePanPointer.current !== e.pointerId) return
      e.stopPropagation()
      panHandlers.current.move(e)
    }
    const up = (e: PointerEvent) => {
      if (middlePanPointer.current !== e.pointerId) return
      e.preventDefault(); e.stopPropagation()
      // the pan's own 3 px threshold decides click from drag; a cancel is neither
      const d = panRef.current
      const still = e.type === 'pointerup' && !!d && !d.moved
        && Math.abs(e.clientX - d.sx) + Math.abs(e.clientY - d.sy) <= 3
      const target = middlePress.current
      middlePress.current = null
      panHandlers.current.up(e)
      middlePanPointer.current = null
      if (still) middleClickRef.current(e, target)
    }
    const lost = (e: PointerEvent) => {
      if (middlePanPointer.current !== e.pointerId) return
      middlePanPointer.current = null
      middlePress.current = null
      eyePressRef.current = false
      panRef.current = null
    }
    const blockDefault = (e: MouseEvent) => {
      if (e.button !== 1) return
      e.preventDefault(); e.stopPropagation()
    }
    el.addEventListener('pointerdown', down, true)
    el.addEventListener('pointermove', move, true)
    el.addEventListener('pointerup', up, true)
    el.addEventListener('pointercancel', up, true)
    el.addEventListener('lostpointercapture', lost, true)
    el.addEventListener('mousedown', blockDefault, true)
    el.addEventListener('mouseup', blockDefault, true)
    el.addEventListener('auxclick', blockDefault, true)
    return () => {
      el.removeEventListener('pointerdown', down, true)
      el.removeEventListener('pointermove', move, true)
      el.removeEventListener('pointerup', up, true)
      el.removeEventListener('pointercancel', up, true)
      el.removeEventListener('lostpointercapture', lost, true)
      el.removeEventListener('mousedown', blockDefault, true)
      el.removeEventListener('mouseup', blockDefault, true)
      el.removeEventListener('auxclick', blockDefault, true)
      const pointer = middlePanPointer.current
      if (pointer !== null) {
        middlePanPointer.current = null
        eyePressRef.current = false
        panRef.current = null
        if (el.hasPointerCapture(pointer)) el.releasePointerCapture(pointer)
      }
    }
  }, [worldHidden])

  // ----------------------------------------------------------- node dragging
  const descendantsOf = (id: string) => {
    const out = new Set<string>()
    const walk = (k: string) => mapRef.current.get(k)?.children.forEach((c) => { out.add(c.id); walk(c.id) })
    walk(id)
    return out
  }

  /** The mailbox drop: grant the org-mailbox audience to an agent, or to a project (it queues the mail). */
  /** The mailbox drop's other choice: a weak link (sends as the org; the holder keeps the arriving mail). */
  const grantWeak = (id: string) => audienceAction(slug, 'grant', id, 'extern-weak')
    .then(() => toast([`${id} may now send mail as the org (weak link); new outside mail still goes to the mailbox's holder`],
      () => audienceAction(slug, 'revoke', id, EXTERN_WEAK).catch(() => {})))
    .catch((err: Error) => toast([`error: ${err.message}`]))

  const grantInbox = (id: string) => audienceAction(slug, 'grant', id, 'extern')
    .then(() => toast([mapRef.current.get(id)?.kind === 'project'
        ? `${id} now receives the org mailbox's outside mail in its queue`
        : `${id} now reads and answers the org mailbox`],
      () => audienceAction(slug, 'revoke', id, EXTERN).catch(() => {})))
    .catch((err: Error) => toast([`error: ${err.message}`]))

  /** The thread chip under a point, while the chips are drawn (not at far zoom, not folded into "N threads"). */
  const threadChipAt = (world: Pt, dragId?: string) => {
    if (compact || lod === 'mini' || tree.org_inbox?.enabled === false || !tree.org_inbox?.visible) return null
    // only a live node is linked to a thread: a retired one is offered no chip (the engine would refuse it)
    if (dragId !== undefined && mapRef.current.get(dragId)?.state !== 'live') return null
    const chips = threadChips(tree.org_inbox)
    if (chips.folded) return null
    for (const t of chips.threads) {
      const p = posOf(threadChipId(t))
      if (p && world.x >= p.x && world.x <= p.x + DOG_W && world.y >= p.y && world.y <= p.y + DOG_H) return t
    }
    return null
  }
  const threadOfChip = (chipId: string | null) => chipId
    ? threadChips(tree.org_inbox).threads.find((t) => threadChipId(t) === chipId) ?? null : null
  /** Bind the thread to the node, or give it a weak link; the toast says which, a refusal says the engine's words. */
  const linkThread = (id: string, project: boolean, peer: string, name: string, role: 'primary' | 'weak') =>
    orgThreadAction(slug, { action: 'grant', peer, thread: name, ...(project ? { project: id } : { agent: id }), role })
      .then((r) => toast([role === 'weak' ? `${id} has a weak link to the thread ${name}` : `${id} is the binder of the thread ${name}`,
        ...(r.warnings ?? [])]))
      .catch((e: Error) => toast([`error: ${e.message}`]))
  const dropTargetAt = (world: Pt, dragId: string): string | null => {
    const banned = descendantsOf(dragId); banned.add(dragId); banned.add(DRAFT)
    // a thread chip sits under the mailbox tile and is a target of its own (checked first: it is the smaller one)
    {
      const chip = threadChipAt(world, dragId)
      if (chip) return threadChipId(chip)
    }
    // C0: the org-mailbox panel is a drop target too — dropping an agent on it
    // GRANTS the org-mailbox audience (reorder-style interaction, user ruling).
    // posOf(INBOX) exists only while the panel is laid out (= visible), which
    // keeps this check ref-safe inside a drag.
    {
      const p = posOf(INBOX)
      if (p) {
        const { w, h } = sizeOf(INBOX)
        if (world.x >= p.x && world.x <= p.x + w
          && world.y >= p.y && world.y <= p.y + h) return INBOX
      }
    }
    for (const [id] of targetRef.current) {
      if (banned.has(id)) continue
      const n = mapRef.current.get(id)
      if (id !== USER && n?.state !== 'live') continue
      const p = posOf(id)!
      const { w, h } = sizeOf(id)
      if (world.x >= p.x && world.x <= p.x + w && world.y >= p.y && world.y <= p.y + h) return id
    }
    return null
  }

  const startNodeDrag = (e: React.PointerEvent<HTMLDivElement>, id: string) => {
    if (e.button !== 0) return
    // mobile: drag-to-reparent/reorder is desktop-only (spec §6 — no hover
    // preview, no unoccluded drop target, no cheap escape under a finger).
    // No capture and no stopPropagation: the press bubbles to the viewport,
    // which pans on move and opens the card on a still release.
    if (isMobile) return
    // UX7: `.hsof-bridge` is a DOM child of `.sq` positioned OUTSIDE the
    // card's box with unconditional pointer-events, so a press on it (open
    // canvas beside the card, visually) bubbled here and dragged the whole
    // subtree. Excluded like `.cbar`/`.desk-body`; hover reach is unchanged.
    if ((e.target as Element).closest('button, input, textarea, select, .cbar, .desk-body, .hsof-bridge')) return
    if (mapRef.current.get(id)?.isBearerOf) {   // lineage cards are not org nodes
      e.stopPropagation()
      nodeDrag.current = { id, sx: e.clientX, sy: e.clientY, bases: new Map(), moved: false }
      wakeSprings()
      return
    }
    e.stopPropagation()
    // the grabbed node carries its FULL subtree (user ruling) — record every
    // member's position so they all move as one rigid group
    const bases = new Map<string, Pt>()
    for (const k of [id, ...descendantsOf(id)]) {
      const p = posOf(k)
      if (p) bases.set(k, { x: p.x, y: p.y })
    }
    // Watchdog satellites belong to the same rigid drag group as their
    // owners, including descendants. Sharing bases also suspends their
    // springs during drag and restores them with the node on cancellation.
    for (const w of tree.watchdogs ?? []) {
      if (!bases.has(w.owner)) continue
      const key = 'dog:' + w.id, p = posOf(key)
      if (p) bases.set(key, { x: p.x, y: p.y })
    }
    // Archived runs share the layout, but moves still require live parents.
    // Keep ordinary subtree dragging until every project in the run is live.
    const candidate = rearrangeBunches ? bunches.get(id) : undefined
    const group = candidate?.members.every((n, i) => {
      const physical = map.get(n.id)
      // A visual run may span hidden retired branches. Rotation still needs
      // the complete physical chain; otherwise retain ordinary subtree drag.
      return physical?.state === 'live' && !physical.hidden_retired_children
        && (i === candidate.members.length - 1 || physical.children.length === 1)
    }) ? candidate : undefined
    const positions = new Map<string, Pt>(group?.members.flatMap(n => {
      const p = targetRef.current.get(n.id)
      return p ? [[n.id, { ...p }] as [string, Pt]] : []
    }) ?? [])
    const points = [...positions.values()]
    nodeDrag.current = { id, sx: e.clientX, sy: e.clientY, bases, moved: false,
      bunch: group && points.length === group.members.length ? {
        ids: group.members.map(n => n.id), positions,
        left: Math.min(...points.map(p => p.x)) - 32,
        right: Math.max(...points.map(p => p.x)) + NODE_W + 32,
        top: Math.min(...points.map(p => p.y)) - 32,
        bottom: Math.max(...points.map(p => p.y)) + NODE_H + 32,
      } : undefined }
    wakeSprings()
    e.currentTarget.setPointerCapture(e.pointerId)
  }
  const moveNodeDrag = (e: React.PointerEvent<HTMLDivElement>, id: string) => {
    const d = nodeDrag.current
    if (!d || d.id !== id) return
    // the release happened where this window could not hear it: the drag is over, as a cancel (dragrelease.ts)
    if (dragReleaseMissed(e.type, e.buttons)) { abortNodeDrag(e, id); return }
    wakeSprings()   // (a no-op while the drag keeps the loop running; restarts it if anything let it sleep)
    const z = viewRef.current.z
    // №23: edge-pan — in a wide org, drag source and target don't fit one
    // screen and the drag used to dead-stop at the window edge. Nearing an
    // edge pans the camera; the pan shifts the world under the cursor, so
    // it also counts into the node's drag delta (sx/sy compensate).
    const vp = viewportRef.current?.getBoundingClientRect()
    if (vp) {
      const M = 48, SPEED = 14
      let px = 0, py = 0
      if (e.clientX < vp.left + M) px = SPEED
      else if (e.clientX > vp.right - M) px = -SPEED
      if (e.clientY < vp.top + M) py = SPEED
      else if (e.clientY > vp.bottom - M) py = -SPEED
      if (px || py) {
        const cur = viewRef.current
        const nv = { ...cur, x: cur.x + px, y: cur.y + py }
        viewRef.current = nv
        setView(nv)
        d.sx += px; d.sy += py
      }
    }
    const dx = (e.clientX - d.sx) / z, dy = (e.clientY - d.sy) / z
    if (Math.abs(dx) + Math.abs(dy) > 5 / z) d.moved = true
    if (!d.moved) return
    const world = toWorld(e), bunch = d.bunch
    // Recheck on release too: switching off mid-drag must never submit a rotation.
    d.inBunch = projectBunchRearrangeOn() && !!bunch && world.x >= bunch.left && world.x <= bunch.right
      && world.y >= bunch.top && world.y <= bunch.bottom
    for (const [k, b] of d.bases) {
      const s = springs.current.get(k)
      const travels = !d.inBunch || k === id || (tree.watchdogs ?? []).some(w => k === 'dog:' + w.id && w.owner === id)
      if (s) { s.x = b.x + (travels ? dx : 0); s.y = b.y + (travels ? dy : 0); s.vx = 0; s.vy = 0 }
    }
    if (d.inBunch && bunch) {
      setDropId(null)
      d.reorder = projectBunchInsertion(bunch.ids.filter(k => k !== id), bunch.positions,
        { x: world.x - NODE_W / 2, y: world.y - NODE_H / 2 })
      setFrame(f => f + 1)
      return
    }
    const drop = dropTargetAt(toWorld(e), id)
    setDropId(drop)
    setInboxHint(drop === INBOX ? inboxDropHint(tree.org_inbox, id, mapRef.current.get(id)?.kind, inboxDragModeRef.current) : null)
    {
      const chip = threadOfChip(drop)
      setThreadHint(chip ? threadDropHint(chip, id, mapRef.current.get(id)?.kind, inboxDragModeRef.current, tree.org_inbox?.multi_holder_enabled === true) : null)
    }
    d.reorder = undefined
    const parent = mapRef.current.get(id)?.parent
    if (!drop || drop === parent) {
      const pile = pileOfRef.current.get(id)
      const members = new Set(pile?.kind === 'a' && pile.front === id ? pile.list : [id])
      const sibs = (mapRef.current.get(parent!)?.children ?? []).map(c => c.id)
        .filter(k => k !== DRAFT && !members.has(k) && liveSibling(k)
          && (chartLayout !== 'circular' || !hiddenRef.current.has(k)))
      const eye = targetRef.current.get(USER), point = springs.current.get(id)
      if (point) d.reorder = chartLayout === 'circular'
        ? eye ? ringReorderSlot(sibs, targetRef.current, eye, point) : undefined
        : rowReorderSlot(sibs, targetRef.current, point)
    }
  }
  // A REORDER ANCHOR IS A LIVE SIBLING. The engine places a node only among its live siblings and refuses
  // before/after naming any other (domain/ops/ordering.rs). A retired sibling is still a child in the tree, so
  // when one sorted last (the Unity org's shader-editing project, USER 2026-11-17 m61a1e8d5f01a) the last slot
  // asked for { after: <retired> } and every drop there was refused.
  const liveSibling = (k: string) => mapRef.current.get(k)?.state === 'live'
  const abortNodeDrag = (_e: unknown, id: string) => {
    // pointercancel path: restore the recorded bases and commit NOTHING —
    // see the NodeSquare comment (a cancel routed through endNodeDrag's
    // no-drop branch issued an unconditional reorder POST)
    const d = nodeDrag.current
    if (!d || d.id !== id) return
    nodeDrag.current = null
    setDropId(null)
    for (const [k, b] of d.bases) {
      const s = springs.current.get(k)
      if (s) { s.x = b.x; s.y = b.y; s.vx = 0; s.vy = 0 }
    }
    setFrame((f) => f + 1)
  }
  // the window lost the focus in the middle of a drag: its release will not come here (dragrelease.ts)
  abortNodeDragRef.current = abortNodeDrag
  const endNodeDrag = (e: React.PointerEvent<HTMLDivElement>, id: string,
    node: CanvasNode, focused: boolean) => {
    const d = nodeDrag.current
    if (!d || d.id !== id) return
    // Include the release coordinates even if its last pointermove was coalesced.
    if (d.moved) moveNodeDrag(e, id)
    nodeDrag.current = null
    const drop = dropTargetAt(toWorld(e), id)
    setDropId(null)
    if (!d.moved) {                       // a plain click → walk to the desk
      // a project walks to its project desk like an agent (user 2026-10-17 19:38Z)
      if (!focused && id !== USER && node.state !== 'draft') centerOn(id)
      return
    }
    if (node.state === 'draft' || id === USER) return
    const parent = mapRef.current.get(id)?.parent
    const ancestors: string[] = []
    let cur = parent
    while (cur != null) { ancestors.push(cur); cur = mapRef.current.get(cur)?.parent }

    const finish = () => setFrame((f) => f + 1)   // springs glide back/onward
    if (d.inBunch && d.bunch && d.reorder) {
      try {
        if (pendingBunch) throw new Error('Wait for the current project reorder to finish.')
        const rotation = projectBunchRotation(shownTree, d.bunch.ids, id, d.reorder.request)
        if (!rotation) { finish(); return }
        const entry = { ...rotation, settled: false }
        setPendingBunch(entry)
        userGesture(slug, rotation.steps, `Reorder project ${id}`)
          .then(r => {
            setPendingBunch(current => current === entry ? { ...entry, settled: true } : current)
            if (bunchTimer.current !== null) clearTimeout(bunchTimer.current)
            bunchTimer.current = setTimeout(() => setPendingBunch(current =>
              current?.steps === entry.steps ? null : current), PENDING_MOVE_MS)
            toast([`${id} reordered in its project bunch`], historyUndo(slug, r))
          })
          .catch((error: Error) => {
            setPendingBunch(current => current === entry ? null : current)
            toast([`error: ${error.message}`])
          }).finally(finish)
      } catch (error) { toast([`error: ${(error as Error).message}`]); finish() }
      return
    }
    {
      // dropping on a thread chip links the node to that thread, never reparents it. What it does is the App
      // setting's, as for the tile: bind at once, ask first, or a weak link (hubthreads.ts `threadChipDropAction`)
      const chip = threadOfChip(drop)
      if (chip) {
        setThreadHint(null)
        const project = mapRef.current.get(id)?.kind === 'project'
        const action = threadChipDropAction(chip, id, mapRef.current.get(id)?.kind, inboxDragModeRef.current, tree.org_inbox?.multi_holder_enabled === true)
        if (action.kind === 'noop') { toast([action.why]); finish(); return }
        if (action.kind === 'ask') {
          setThreadDrop({ id, project, peer: chip.peer, name: chip.name, replaces: action.replaces, weakOk: action.weakOk })
          finish()
          return
        }
        void linkThread(id, project, chip.peer, chip.name, action.kind === 'weak' ? 'weak' : 'primary').finally(finish)
        return
      }
    }
    if (drop === INBOX) {
      if (!targetRef.current.has(INBOX)) { finish(); return }
      // dropping on the mailbox grants an org-mailbox audience, never reparents. What it grants is the App
      // setting's (USER 2026-11-25 m3f7018605789): the holder at once (default), ask first (spec rev 2 §4.2),
      // or a weak link when the mailbox already has a holder.
      const action = inboxDropAction(tree.org_inbox, id, mapRef.current.get(id)?.kind, inboxDragModeRef.current)
      if (action.kind === 'ask') {
        const fourth = tileThreadChoice(tree.org_inbox, tree.net?.hubs, mapRef.current.get(id)?.kind)
        setReplaceHolder({ id, current: action.current, multi: action.multi, weakOk: action.weakOk,
          thread: fourth.offer ? { why: fourth.disabled } : undefined })
        finish()
        return
      }
      if (action.kind === 'noop') { toast([action.why]); finish(); return }
      ;(action.kind === 'weak' ? grantWeak(id) : grantInbox(id)).finally(finish)
      return
    }
    if (drop && drop !== parent) {
      const body = drop === USER
        ? { op: 'promote', node: id, new_parent: null }
        : ancestors.includes(drop)
          ? { op: 'promote', node: id, new_parent: drop }
          : { op: 'demote', node: id, new_parent: drop }
      // shown at once; the op and the tree read after it confirm it later,
      // and a refusal (already toasted by `op`) sends the card back
      const moveShown = (b: Parameters<OpFn>[0], to: string | null) => {
        const entry: PendingMove = { to, settled: false }
        setPendingOrders(m => new Map([...m].filter(([, e]) => !e.block.includes(id))))
        setPendingMoves((m) => new Map(m).set(id, entry))
        return op(b).then(
          r => { settlePendingMove(id, entry); return r },
          (e: unknown) => { dropPendingMove(id, entry); throw e })
      }
      // №17: a re-parent is one mis-drag away — the toast carries the reverse
      moveShown(body, drop === USER ? null : drop).then(r => toast(
        [`${id} moved under ${drop === USER ? 'top level' : drop}`],
        tree.undo_history ? historyUndo(slug, r) : () => moveShown({ op: 'move', node: id, new_parent: parent ?? null },
          parent == null || parent === USER ? null : parent)
          .catch(() => {})))
        .catch(() => {}).finally(finish)
      return
    }
    // no (new) target → reorder by angle on a ring, by dropped x in a row
    const cohort = (mapRef.current.get(parent!)?.children ?? [])
      .map((c) => c.id).filter((k) => k !== DRAFT)
    // RETIRED STACK (user note 2026-08-06): dragging the front drags the
    // WHOLE stack — every member moves as one contiguous block in canonical
    // (child-list) order, committed member-by-member behind the same anchor.
    // Anchors are always NON-members: buried cards are invisible and their
    // layout positions alias the front's, so they cannot order anything.
    const pile = pileOfRef.current.get(id)
    const block = pile && pile.kind === 'a' && pile.front === id
      ? pile.list : [id]
    const members = new Set(block)
    const sibs = cohort.filter((k) => !members.has(k) && liveSibling(k))
    if (!sibs.length) { finish(); return }
    const first = block[0]!
    const oldIdx = cohort.indexOf(first)
    const beforeOld = cohort.slice(0, Math.max(oldIdx, 0)).reverse()
      .find((k) => !members.has(k) && liveSibling(k))
    const oldReq = beforeOld ? { after: beforeOld }
      : { before: sibs.find((k) => cohort.indexOf(k) > oldIdx) ?? sibs[0]! }
    const x = springs.current.get(id)?.x ?? 0
    const beforeSib = sibs.find((k) => (targetRef.current.get(k)?.x ?? 0) > x)
    const req = chartLayout === 'circular' ? d.reorder?.request
      : beforeSib ? { before: beforeSib } : { after: sibs[sibs.length - 1] }
    if (!req) { finish(); return }
    const chain = async (lead: ReorderSlot) => {
      const entry: PendingOrder = {
        parent: parent == null || parent === USER ? null : parent,
        block, slot: lead, settled: false,
      }
      setPendingOrders(m => {
        const next = new Map([...m].filter(([, e]) => !e.block.some(k => members.has(k))))
        next.set(id, entry); return next
      })
      try {
        if (tree.undo_history) {
          const r = await userGesture(slug, block.map((member, index) => ({
            op: 'reorder', node: member, ...(index ? { after: block[index - 1] } : lead),
          })), `Reorder ${id}`)
          settlePendingOrder(id, entry)
          return r
        }
        let prev: string | null = null
        for (const member of block) {
          await reorderNode(slug, member, prev ? { after: prev } : lead)
          prev = member
        }
        settlePendingOrder(id, entry)
      } catch (error) {
        dropPendingOrder(id, entry)
        throw error
      }
    }
    // №17: a successful accidental reorder used to be completely silent
    chain(req)
      .then(r => toast([block.length > 1
        ? `${id} reordered (with its ${block.length - 1} stacked sibling`
          + (block.length > 2 ? 's)' : ')')
        : `${id} reordered`],
        tree.undo_history ? historyUndo(slug, r ?? {}) : () => chain(oldReq).catch(() => {})))
      .catch((err: Error) => toast([`error: ${err.message}`])).finally(finish)
  }

  // ------------------------------------------------------- focus (the desk)
  // `nearestId` is the card the camera is on, and its desk OPENS there even
  // while the agent is pinned: 4.6.1 (USER 2026-11-15 mbf1f1ca2cfe9 item 2,
  // "it should always show in both locations at once; on the canvas, in a
  // pinned / popped out desk") replaces FR-3's "pinned means pinned"
  // placeholder. The views share one draft (deskhosts.tsx), so two mounted
  // desks no longer fight over the composer key.
  //   Pinned ids are deliberately NOT skipped in the nearest search: at desk
  // zoom the focus radius is 1.6 cards, so skipping would hand focus to the
  // pinned card's NEIGHBOUR — zooming into A would open B's desk.
  const nearestId = useMemo(() => {
    if (glideUnfocus || view.z < Z_DESK) return null
    const vp = viewportSize.w > 0 && viewportSize.h > 0
      ? { width: viewportSize.w, height: viewportSize.h }
      : viewportRef.current?.getBoundingClientRect()
    // ⚠ THE SEARCH CENTRE MUST BE THE REGION'S, NOT THE VIEWPORT'S
    // (w14aace89, review 2026-09-05). This asks "which card is the camera
    // sitting on"; `focusView` now parks the focused card at the centre of
    // the FREE REGION, so measuring from the viewport centre asks about a
    // point the camera was never aiming at. With a pin taking one side, the
    // focused card sits an entire half-viewport away from `vp.width / 2` —
    // far enough to exceed the 1.6-card radius below and open NO desk, or to
    // hand focus to whichever card happens to lie nearer the middle instead.
    const nvReg = vp ? regionOf(vp) : null
    const nvR = nvReg && nvReg.status !== 'blocked' ? nvReg.rect : null
    const cw = nvR ? nvR.x + nvR.w / 2 : (vp ? vp.width / 2 : 500)
    const ch = nvR ? nvR.y + nvR.h / 2 : (vp ? vp.height / 2 : 350)
    let best: string | null = null, bestD = Infinity
    for (const [id] of target) {
      if (id === DRAFT) continue         // the EYE can be a desk too (switchboard)
      if (hidden.has(id)) continue       // piled-away retirees never take focus
      const p = posOf(id)!
      const sx = (p.x + NODE_W / 2) * view.z + view.x
      const sy = (p.y + NODE_H / 2) * view.z + view.y
      const d = Math.hypot(sx - cw, sy - ch)
      if (d < bestD) { bestD = d; best = id }
    }
    // the SWITCHBOARD is a full-screen surface (user ruling): the eye's desk
    // triggers only when the zoom actually approaches screen-filling — far
    // later than an agent's desk; below that the eye stays a plain card
    if (best === USER) {
      // ⚠ MEASURE "SCREEN-FILLING" AGAINST THE SAME SPACE THE CAMERA AIMED AT
      // (w14aace89). This gate asks whether the zoom approaches the one that
      // FILLS the surface; `focusView` now fills the free region rather than
      // the whole viewport, so leaving `vp.height` here compared the camera's
      // achieved zoom against a target it was never trying to reach. With a
      // pin taking half the height the eye focused at ~2.7 while the gate
      // still demanded ~5.2, and the switchboard could never open at all while
      // any pin was up. Caught by focusspace.test.tsx §5, which measured the
      // eye's RENDERED width and found the unfocused square.
      const fillR = vp ? regionOf(vp).rect : null
      const zFill = fillR
        ? Math.min(Z_MAX, (fillR.h - 48) / USER_H,
          (fillR.w - 48) / eyeWorldW(fillR))
        : Z_MAX
      if (view.z < zFill * 0.85) return null
    }
    return bestD < NODE_W * 1.6 * view.z ? best : null
    // `pins` is a dependency because the two region reads above move with it:
    // pinning or dragging a window changes both the search centre and the
    // eye's fill threshold WITHOUT the camera moving, and `view` alone would
    // leave this memo holding a verdict computed against the old free space.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [view, target, hidden, pins, viewportSize, glideUnfocus])
  const focusId = nearestId
  focusRef.current = focusId
  // Wake the spring loop only when targets, folds, drafts, hires, org, or focused desk change
  // — never on pure camera pan/zoom commits (4.8.1 Issue 9).
  useEffect(() => { wakeSprings() }, [wakeSprings, target, focusId, slug, collapsedView, draft, pendingHire])
  useEffect(() => () => setButtonAgent(slug, null), [slug])
  // the camera's desk is published when it CHANGES, not on every tree refresh:
  // a re-publish of the same desk would claim it was focused again, over a
  // pinned desk the user has used since (review-sol 2026-10-01, the canvas
  // menu's "Focus last desk" reads this selection)
  const camId = focusId
  const camDesk = camId && map.get(camId)?.tier ? camId : null
  useEffect(() => {
    // Animated intermediate desks are not visits. Overview preserves memory.
    if (worldHidden || animBusyRef.current || wheelBusyRef.current || panRef.current) return
    const previous = navigationCamera.current
    if (previous?.org === slug && previous.id === camId) return
    navigationCamera.current = { org: slug, id: camId }
    navigationDesks.current.record(slug, camId ? mapRef.current.get(camId) : undefined)
  }, [slug, worldHidden, camId, view])
  useEffect(() => {
    if (worldHidden) return // the Attention desk owns focus while it is shown
    // The shared publication also runs while a glide passes another desk.
    publishingCameraFocus.current = true
    try { setButtonAgent(slug, camDesk) }
    finally { publishingCameraFocus.current = false }
  }, [slug, worldHidden, camDesk])
  // THE CANVAS'S OWN MENU (user 2026-10-01): a right-click on EMPTY canvas
  // offers the nav cluster's two camera moves, through the very handlers the
  // buttons call, plus the agent desk focused most recently in this window
  // (the switchboard is not an agent desk; it has its own entry). "Focused" is
  // read where every desk surface already reports it — the camera opening a
  // desk, a click or keystroke in a pinned desk window, the Attention panel —
  // the per-window button-colour selection (buttoncolours.ts), which only
  // ever names agents; it clears when focus leaves, the last one is kept here.
  // RETIRING THE FOCUSED DESK returns the camera to the whole-org fit (user
  // 2026-10-10), whoever retired it — this watches the tree, not the click.
  // `liveDesk` is the last agent desk the camera sat on while it was live; a
  // different desk (or the overview) replaces it, so only the focused agent's
  // own retirement moves the camera.
  const liveDesk = useRef<string | null>(null)
  useEffect(() => {
    const prev = liveDesk.current
    if (prev && (map.get(prev)?.state ?? 'archived') === 'archived') {
      liveDesk.current = null
      fitAll()
    }
    const cur = camDesk && map.get(camDesk)
    liveDesk.current = cur && cur.state !== 'archived' ? camDesk : null
  }, [map, camDesk, fitAll])
  const hudFit = () => fitAll()
  const hudSwitchboard = () => centerOn(USER)
  const [lastDesk, setLastDesk] = useState<string | null>(null)
  useEffect(() => {
    setLastDesk(null)
    const read = () => {
      const id = buttonAgentOf(slug)
      if (!id) return
      setLastDesk(id)
      // A glide may pass another desk before reaching its destination.
      if (keyboardDestination.current && camIntent.current?.kind === 'focus'
          && id !== keyboardDestination.current) return
      const node = mapRef.current.get(id)
      if (!publishingCameraFocus.current) navigationDesks.current.record(slug, node)
      if (node?.tier && node.kind !== 'project' && !node.isBearerOf && node.state !== 'draft')
        agentFocusHistory(slug).record(id)
    }
    read()
    return onButtonAgent(read)
  }, [slug])
  const canvasMenu = useContextMenu(toast)
  const canvasMenuEntries = (): MenuEntry[] => {
    const last = lastDesk ? map.get(lastDesk) : undefined
    const can = !!last && last.state !== 'archived'
    return [
      { label: sentence(HUD_FIT), title: orgNavigationTooltip(HUD_FIT, 'fitOrg'), onSelect: hudFit },
      { label: sentence(HUD_SWITCHBOARD), title: orgNavigationTooltip(HUD_SWITCHBOARD, 'switchboard'), onSelect: hudSwitchboard },
      { label: can ? `Focus last desk (${lastDesk})` : 'Focus last desk',
        title: orgNavigationTooltip('Focus last desk', 'lastDesk'),
        onSelect: () => { if (can) centerOn(lastDesk!) }, disabled: !can },
      // the top-level import is the switchboard's entry (USER 2026-12-08 m750caa965746)
    ]
  }
  useLayoutEffect(() => {
    if (!canvasShortcuts) return
    // A pinned modal panel is a modeless window, despite its component being
    // a dialog. Only a live modal dialog or menu should suspend canvas moves.
    const allowed = () => !document.querySelector(
      '[aria-modal="true"], [role="dialog"]:not(.modalpin-win), [role="menu"]')
    const navigate = (direction: OrgDirection) => () => {
      if (!allowed()) return
      const current = navigationDesks.current.origin(slug,
        keyboardDestination.current ?? buttonAgentOf(slug) ?? focusRef.current, map, target, hidden)
      const next = orgNavigationTarget(direction, current, map, target, hidden, chartLayout === 'circular')
      if (next && next !== current) centerOn(next)
    }
    const actions = {
      fitOrg: () => { if (allowed()) { keyboardDestination.current = ''; fitAll() } },
      lastDesk: () => {
        const last = lastDesk ? map.get(lastDesk) : undefined
        if (allowed() && last && last.state !== 'archived') centerOn(lastDesk!)
      },
      switchboard: () => { if (allowed()) centerOn(USER) },
      parentNode: navigate('up'),
      childNode: navigate('down'),
      previousNode: navigate('previous'),
      nextNode: navigate('next'),
      previousAgent: () => {
        if (!allowed()) return
        const current = keyboardDestination.current ?? buttonAgentOf(slug) ?? focusRef.current
        const previous = agentFocusHistory(slug).back(current, id => {
          const node = map.get(id)
          return !!node?.tier && node.kind !== 'project' && !node.isBearerOf && node.state !== 'draft'
        })
        if (previous) centerOn(previous)
      },
    }
    canvasShortcuts.current = actions
    return () => { if (canvasShortcuts.current === actions) canvasShortcuts.current = null }
  }, [canvasShortcuts, fitAll, centerOn, lastDesk, map, target, hidden, chartLayout, slug])
  // empty background only: the viewport itself or the world plane under the
  // cards. Cards, desks, pins and the HUD are other elements and keep their
  // own menus (or the browser's); the dot grid and the wire layers are
  // pointer-events: none, so a press there lands on one of these two.
  const onCanvasContextMenu = (e: React.MouseEvent<HTMLDivElement>) => {
    const t = e.target as Element
    if (t !== e.currentTarget && !t.classList?.contains('space')) return
    canvasMenu.open(e, canvasMenuEntries)
  }
  // App reads the selected tree from this registration. Owners release
  // their contribution on unmount/org change, never on omission.
  const treeSelectionOwner = useRef({})
  const savedSelection = useMemo(() => savedTreeSelection(slug), [slug])
  const browse: TreeBrowse | null = trayOpen && trayArch
        ? trayQ.trim() ? { kind: 'search', query: trayQ.trim() } : { kind: 'all' }
        : null
  const selectedTreeState = JSON.stringify({
    include: [...new Set([...(restoredModalOrg.current === slug ? [] : savedSelection.include),
      ...restoreDesks.map(([, id]) => id), ...pins.map(pin => pin.id), ...shownRetired,
      lineageId, ...instanceLists.flatMap(list => list.ids), tempDeskId, sheetId,
      draftOrigin.current?.target?.id, draftReturn.current?.target?.id,
      focusId, draft?.parent, draft?.beside?.anchor, draft?.above?.anchor, pendingJump?.id,
    ].filter((id): id is string => !!id && id !== USER && id !== DRAFT))].sort(),
    hideRetired, fronts: retiredFronts(pileFront), browse,
  })
  useLayoutEffect(() => {
    treeSelections.set(slug, treeSelectionOwner.current, JSON.parse(selectedTreeState))
  }, [slug, selectedTreeState])
  useLayoutEffect(() => {
    const owner = treeSelectionOwner.current
    return () => treeSelections.release(slug, owner)
  }, [slug])

  // FR-3 — world → VIEWPORT px for one node's card, read NOW (the position is
  // derived from the tree and moves under a pin at any time; pins.tsx never
  // stores it). Null when the node has no position: gone from the tree.
  const cardRectOf = useCallback((id: string): PinRect | null => {
    if (!mapRef.current.has(id)) return null
    const p = posOf(id)
    if (!p) return null
    const v = viewRef.current
    const { w, h } = sizeOf(id)
    return { x: p.x * v.z + v.x, y: p.y * v.z + v.y, w: w * v.z, h: h * v.z }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])
  const vpSizeNow = () => {
    const r = viewportRef.current?.getBoundingClientRect()
    return r && r.width > 0 && r.height > 0 ? { w: r.width, h: r.height } : null
  }
  /** the desk header's pin button: detach this desk into a window placed
   *  exactly over the card it came from — the camera does not move, and the
   *  card underneath keeps showing the same live desk */
  const pinDesk = (id: string): boolean => {
    const at = cardRectOf(id)
    if (!at) return false
    // at least the default desk size (pins.tsx PIN_DESK_DEFAULT_W): the card's
    // own size at far zoom is a sliver no desk fits in (UI audit 2026-11-09)
    const r = addPin(slug, id, deskPinDefault(at, vpSizeNow()))
    if (!r.ok) toast([r.reason])
    return r.ok
  }

  /** hide an explicitly revealed retired agent again (hide-retired setting) */
  const dismissRetiredAgent = useCallback((id: string) => {
    if (!shownRetired.has(id) || mapRef.current.get(id)?.state !== 'archived') return
    if (pinnedIdsRef.current.has(id)) {
      removePin(slug, id)
    }
    setLineageId((cur) => (cur === id ? null : cur))
    const hadSurface = instanceLists.some(list => list.has(id))
    for (const list of instanceLists) list.close(id)
    setSheetId((cur) => (cur === id ? null : cur))

    const wasFocused = focusRef.current === id || nearestId === id
      || (camIntent.current?.kind === 'focus' && camIntent.current.id === id)
    const hasActiveSurface = hadSurface || lineageId === id || sheetId === id
      || pinnedIdsRef.current.has(id)
    const parentId = mapRef.current.get(id)?.parent
    const validParent = parentId && mapRef.current.has(parentId) && !prunedRef.current.has(parentId)
    const fallbackId = validParent ? parentId : USER

    // The projection ref is updated by an effect after React commits the
    // state change. Mark the dismissed id immediately so a synchronous
    // fallback focus cannot mistake it for a still-hidden target and reveal
    // it again through centerOn.
    const nextPruned = new Set(prunedRef.current)
    nextPruned.add(id)
    prunedRef.current = nextPruned

    setShownRetired((prev) => {
      if (!prev.has(id)) return prev
      const next = new Set(prev)
      next.delete(id)
      return next
    })

    // Re-aim only when the dismissed agent owned the current focus/selection
    // or an active dependent surface. Removing that active card can otherwise
    // leave the camera over an empty layout, with neither the parent nor its
    // retired-list token reachable.
    if (wasFocused || hasActiveSurface) centerOn(fallbackId)
  }, [slug, nearestId, shownRetired, lineageId, instanceLists, sheetId, centerOn])

  // THE AGENTS LIST ROW'S CONTEXT MENU (user request 2026-09-12: a row must
  // offer exactly what the agent's own card offers, "with the same ordering,
  // labels, availability, authority checks and behavior"). The entry LIST is
  // not written here — canvas/agentmenu.tsx holds the one copy the card uses
  // too, so the two cannot drift. What is written here is the row's own
  // handlers, which are the canvas's existing ones: the very calls the card
  // is given a few hundred lines below.
  //
  // `go` is the row's navigation (it brings a piled-away agent to the front of
  // its pile first, and at compact it opens the sheet) — the row's answer to
  // the card's "re-centre on me".
  // GOING TO AN AGENT, once. This was written inline in the tray row; the
  // registry below needs exactly the same answer for an arbitrary id, and two
  // copies of "bring it to the front of its pile, then glide or open the
  // sheet" is the drift the ticket exists to stop. The row now calls this too.
  const goToAgent = useCallback((id: string) => {
    const n = map.get(id)
    if (!n) return
    if (hiddenRef.current.has(id)) {
      const par = map.get(id)?.parent
      setFront(par! + (n.state === 'archived' ? '|a' : '|c'), id)
    }
    // mobile sheet gate: the tray is primary navigation at compact (§5.3) —
    // centerOn would glide past the compact zoom clamp
    if (sheetGate()) { setSheetId(id); setTrayOpen(false) }
    else centerOn(id)
  }, [map, setFront, centerOn])
  // ATTRACT MODE (attract/attract.ts): this window's own idle timer and cycle,
  // through the routes above and the shell's inbox/docket jumps
  const attractRunning = useCanvasAttract({
    enabled: attract, slug, tree, map, pinnedIds: () => pinnedIdsRef.current,
    goToAgent, fitAll: () => fitAll(), openDoc: openDocView,
    readerIds: () => agentReaderIds, closeReader: closeAgentReader, onPanel: onAttractPanel, docket: attractDocket,
  })
  // UI stall tooling: node COUNTS for the stall record (never names), read only when a stall is being recorded
  const stallMap = useRef(map)
  stallMap.current = map
  useEffect(() => {
    const count = (want: (n: CanvasNode) => boolean) => () => { let k = 0; for (const n of stallMap.current.values()) if (want(n)) k++; return k }
    registerStallCounts({
      agents: count(n => !!n.tier && n.kind !== 'project' && !n.isBearerOf && n.state !== 'archived' && n.state !== 'draft'),
      projects: count(n => n.kind === 'project'), watchdogs: count(n => n.id.startsWith('dog:')),
    })
  }, [])
  // tell the engine this window's attract mode runs, so it can refuse new questions to the user
  const attractRefuse = useAttractRefuseQuestions()
  useEffect(() => { reportAttract(slug, attractRunning, attractRefuse) }, [slug, attractRunning, attractRefuse])
  useEffect(() => () => reportAttract(slug, false, false), [slug])

  const trayRowMenu = (n: CanvasNode, go: () => void,
    ask: (a: { id: string; kind: RetireKind }) => void,
    deskNow: ReturnType<typeof useDeskActionsNow>): MenuEntry[] => {
    // read at menu-open time, never subscribed to (deskhosts.tsx)
    const desk = deskNow(n)
    return agentMenuEntries(n, {
      onRetiredList: () => setRetiredOpen(n.id), retiredCount: retiredCounts.get(n.id),
      onOpenDesk: go,
      // Focus from an agent link closes the floating panels first (USER 2026-11-25 m9b2f753b0fa5)
      onCloseFloating: () => closeFloatingPanels(slug),
      onInbox: () => openInbox(n.id, { ensureOpen: true }),
      onTeam: () => openTeam(n.id, { ensureOpen: true }),
      onScratchFolder: scratchFolderAction(slug, n.id, toast, n.kind === 'project' ? 'team' : undefined),
      onTeamScratchFolder: scratchFolderAction(slug, n.id, toast, 'team'),
      onDocket: () => openAgentDocket(n.id, { keepOpen: true }),
      onSlots: () => openProjectSlots(n.id),
      onListeners: () => openProjectListeners(n.id),
      onTeamDocket: () => openAgentDocket(n.id, { team: true, keepOpen: true }),
      onPresentations: () => openReader(n.id, { keepOpen: true }),
      onTeamPresentations: () => openReader(n.id, { team: true, keepOpen: true }),
      onLineage: () => toggleLineage(n.id, true),
      onSettings: () => toggleConfig(n.id, true),
      onToggleUserAudience: () => audienceAction(slug,
        (n.audiences_explicit ?? n.audiences_held)?.includes(USER) ? 'revoke' : 'grant', n.id, USER)
        .catch((e: Error) => toast([`error: ${e.message}`])),
      // the same gate the card gets: there is no pinning on mobile
      onPin: !isMobile ? () => pinDesk(n.id) : undefined,
      onShowPin: () => showPin(slug, n.id, vpSizeNow()),
      // The registry mounts an unopened desk without selecting this row.
      onPopout: !isMobile && desk.valid ? desk.requestPopout : undefined,
      onShowWindow: desk.show,
      // No navigation here or in popout. The whole
      // value of this entry is that it does NOT walk the camera to the agent or
      // change which node is focused — a glance, not a placement. It needs no
      // `desk.valid` gate either: the modal renders the canonical desk, which
      // handles an archived or unavailable seat with its own semantics rather
      // than this menu second-guessing them.
      onOpenTemporary: !isMobile ? () => (n.kind === 'project' ? openProjectDesk(n.id) : setTempDeskId(n.id)) : undefined,
      // a project's row: its desk modal pops out, and it hires beside and
      // above as its card's strips do (point 27; review of a590555)
      ...(n.kind === 'project' ? {
        onPopout: !isMobile ? () => openProjectDesk(n.id, true) : undefined,
        onHireBeside: (tier: string) => spawnBeside(n, tier, 'right'),
        onHireAbove: (tier: string) => spawnAbove(n, tier),
      } : {}),
      onHalt: () => { void toggleAgentHalt(slug, n.id, n.halt?.phase, toast) },
      onHire: (tier) => spawn(n.id, tier),
      // the card's "New project…" too: the row and the card are one menu
      onNewProject: () => spawnProject(n.id),
      onPortable: (kind, hasTeam) => openPortable({ kind, org: slug, node: n.id, project: n.kind === 'project', hasTeam }),
      onRetireAsk: (kind) => ask({ id: n.id, kind }),
      onDismiss: hideRetired && n.state === 'archived' && shownRetired.has(n.id)
        ? () => dismissRetiredAgent(n.id) : undefined,
      // same executor, same words as the card's entry — the whole point of
      // this file being the single menu definition
      onContinueOn: (account) => void continueFrozenOnAccount(slug, n.id, account, toast),
    }, {
      claudeHire, codexHire, antigravityHire, openrouterHire, langserverHire, museHire,
      quickChatTier: readQuickChat(slug, tree.quick_chat).tier,
      pinned: pinnedIds.has(n.id),
      detached: desk.detached,
      // a piled agent's card is (or becomes, once the row brings it to the
      // front) a pile front, and a pile front hires nowhere: its edges are the
      // stack. Same answer the card gives, decided before the walk.
      piled: pileByFront.has(n.id) || hidden.has(n.id),
      // Open chat in every agent and project menu (USER 2026-11-25 m0a8fdb69edb9)
      chat: chatTargetFor(map, n),
    })
  }

  // edge JUMP CARDS (user spec 2026-08-17): at desk zoom the focused agent's
  // coworkers (live siblings) are usually off-screen — each adjacent sibling's
  // card hugs its screen side's FREE REGION edge at its own screen elevation
  // (clamped into it) and glides the camera there on click. Only the NEXT
  // sibling over in each direction, and only while that sibling is genuinely
  // not clickable — a visible card needs no proxy.
  //
  // user bug 2026-09-05: BOTH the placement and the "is it already visible?"
  // test use the region, not the window. A sibling under a pin is on-screen
  // but unreachable, so counting it visible suppressed its proxy entirely.
  const edgeJumps = useMemo(() => {
    if (!focusId || compact) return []
    const me = map.get(focusId)
    if (!me || me.id === USER || me.isBearerOf || me.kind === 'project') return []
    const vp = viewportSize.w > 0 && viewportSize.h > 0
      ? { width: viewportSize.w, height: viewportSize.h }
      : viewportRef.current?.getBoundingClientRect()
    if (!vp || !vp.width) return []
    // ⚠ 'blocked' = pins cover the viewport and `rect` is empty; placing
    // against it would put the cards off the top of the screen. Nowhere is
    // better than the window, so fall back to it. A region too small for the
    // tab form is the same deal: degraded, never dropped.
    const reg = freeRegionOf(vp)
    const free = reg.status === 'blocked'
      ? { x: 0, y: 0, w: vp.width, h: vp.height }
      : reg.rect
    const sibs = peerOrder((map.get(me.parent ?? '')?.children ?? [])
      .map((c) => c.id)
      .filter((k) => k !== DRAFT && map.get(k)?.state === 'live'
        && !map.get(k)?.isBearerOf && map.get(k)?.kind !== 'project' && !hidden.has(k) && target.has(k)),
      target, chartLayout === 'circular')
    const at = sibs.indexOf(focusId)
    if (at < 0) return []
    // the FOCUSED desk's own screen rect — every placement is measured against
    // this, not against the window (user bug 2026-08-26)
    const mp = posOf(focusId)
    if (!mp) return []
    const ms = sizeOf(focusId)
    const desk = {
      x0: mp.x * view.z + view.x, y0: mp.y * view.z + view.y,
      x1: (mp.x + ms.w) * view.z + view.x, y1: (mp.y + ms.h) * view.z + view.y,
    }
    const out: {
      n: CanvasNode; side: 'l' | 'r'; y: number; inset: number
      form: EJForm; band: boolean
    }[] = []
    const obstacles = zoomHudRect ? [zoomHudRect] : []
    for (const [k, fallbackSide] of [[sibs[at - 1], 'l'], [sibs[at + 1], 'r']] as const) {
      if (!k) continue
      const n = map.get(k), p = posOf(k)
      if (!n || !p) continue
      const { w, h } = sizeOf(k)
      const x0 = p.x * view.z + view.x, y0 = p.y * view.z + view.y
      const x1 = (p.x + w) * view.z + view.x, y1 = (p.y + h) * view.z + view.y
      // reachable without a proxy = it shows in the free region (unpinned,
      // `free` is the viewport and this is the old test term for term)
      if (x1 > free.x && x0 < free.x + free.w
        && y1 > free.y && y0 < free.y + free.h) continue
      const dx = (x0 + x1) - (desk.x0 + desk.x1)
      const side = dx < 0 ? 'l' : dx > 0 ? 'r' : fallbackSide
      const put = edgeJumpPlacement(side, desk, vp, (y0 + y1) / 2, free, obstacles)
      out.push({ n, side, y: put.y, inset: put.inset, form: put.form, band: put.band })
      const left = side === 'l' ? put.inset : vp.width - put.inset - EJ_FULL
      obstacles.push({ x0: left, x1: left + EJ_FULL, y0: put.y - EJ_H / 2, y1: put.y + EJ_H / 2 })
    }
    return out
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [focusId, map, target, hidden, view, compact, pins, freeRegionOf, chartLayout, zoomHudRect, viewportSize])

  const lod = glideLod ?? (view.z < Z_MINI ? 'mini' : 'norm')
  threadChipsHiddenRef.current = lod === 'mini'
  committedLodRef.current = lod

  const bounds = useMemo(() => {
    let mx = 900, my = 700
    for (const p of target.values()) { mx = Math.max(mx, p.x + 560); my = Math.max(my, p.y + 640) }
    return { w: mx, h: my }
  }, [target])

  // coworkers are wired: adjacent live siblings share a lateral line (§7.6
  // peers may message directly)
  const peerLinks = useMemo(() => {
    const links: [string, string][] = []
    for (const n of map.values()) {
      if (!n.children || n.children.length < 2 || n.isBearerOf || n.peer_mail === false) continue
      const live = n.children.map((c) => c.id).filter((k) => map.get(k)?.state === 'live')
      const sibs = peerOrder(live, target, chartLayout === 'circular')
      links.push(...peerLinkPairs(sibs, (k) => map.get(k)?.kind === 'project'))
    }
    return links
  }, [map, target, chartLayout])

  // at most ONE audience line per DRAWN pair (user bug 2026-08-24): buried
  // pile members sit at exactly their front card's position, so every holder
  // in a retired pile contributed a fully coincident stroke and the stacked
  // alpha made the pile glow. Collapse by the VISUAL pair — endpoints mapped
  // through the pile — keeping the front card's own grant when it is itself a
  // holder, so the surviving raw key is the one whose card is on screen; a
  // pair whose two ends collapse to the same card would be a line to itself
  // and draws nothing.
  const audLines = useMemo(() => {
    const keep = new Map<string, AudienceGrant>()
    for (const a of tree.audiences ?? []) {
      if (!map.has(a.grantor) || !map.has(a.grantee)) continue
      const vg = hidden.get(a.grantor) ?? a.grantor
      const ve = hidden.get(a.grantee) ?? a.grantee
      if (vg === ve) continue
      const vk = vg + '→' + ve
      if (!keep.has(vk) || (a.grantor === vg && a.grantee === ve)) keep.set(vk, a)
    }
    return [...keep.values()]
  }, [tree.audiences, map, hidden])

  // There is one hire form state. The canvas and Attention desk are alternate
  // hosts selected by `worldHidden`; the form fields stay here when a host unmounts.
  const openDraft = (next: DraftState) => {
    if (pendingHireRef.current) return
    pendingProjectRef.current = null
    setPendingProject(null)
    // Keep the original surface when replacing a draft's tier/placement.
    if (!draft) {
      const id = buttonAgentOf(slug) ?? focusRef.current
      const desk = captureDraftDeskFocus(viewportRef.current,
        id ? mapRef.current.get(id) : undefined)
      const intent = camIntent.current ? { ...camIntent.current } : null
      const targetId = intent?.kind === 'focus' ? intent.id : desk?.id
      const node = targetId ? mapRef.current.get(targetId) : undefined
      draftOrigin.current = { view: { ...viewRef.current }, intent, desk,
        target: node ? { id: node.id, generation: node.generation } : null }
    }
    draftReturn.current = null
    if (draftTimer.current !== null) clearTimeout(draftTimer.current)
    if (!draft || !!next.project !== !!draft.project) {
      setDraftForm(next.project ? null : {
        name: '', charter: '', scope: null, chosen: [],
        grant: draftOpeningGrant(next, tree.default_top_grant ?? 50, map),
      })
    }
    draftRef.current = next
    setDraft(next)
    draftTimer.current = setTimeout(() => {
      draftTimer.current = null
      centerOn(DRAFT, Math.min(2.05, Math.max(1.7, viewRef.current.z)))
    }, 60)
  }
  const cancelDraft = useCallback(() => {
    if (pendingHireRef.current) return
    pendingProjectRef.current = null
    setPendingProject(null)
    draftRef.current = null
    if (draftTimer.current !== null) clearTimeout(draftTimer.current)
    draftTimer.current = null
    draftReturn.current = draftOrigin.current
    draftOrigin.current = null
    firstUseCancel(slug)
    setDraftForm(null)
    setDraft(null)
  }, [slug])
  // Removing a draft changes layout. Restore the saved command after layout
  // settles, so whole-org fit remains responsive to later geometry changes.
  // A manual view has no command: restore its exact pan/zoom without inventing one.
  useEffect(() => {
    const saved = draftReturn.current
    if (draft || !saved) return
    let frame = 0, aimed = false
    const started = performance.now()
    const restore = () => {
      if (draftReturn.current !== saved) return
      const node = saved.target ? mapRef.current.get(saved.target.id) : null
      if ((saved.target && (!node || node.generation !== saved.target.generation))
          || performance.now() - started > 10000) {
        draftReturn.current = null
        return
      }
      // Aim at once: the focus and fit targets read the layout's TARGET
      // positions, which already exclude the draft, and a whole-org fit or a
      // focused desk re-aims by itself if the layout moves again.
      if (!aimed && !panRef.current) {
        if (saved.intent?.kind === 'org') fitAll()
        else if (saved.intent?.kind === 'focus')
          centerOn(saved.intent.id, saved.intent.z, saved.intent.onCanvas)
        else animateTo(saved.view)
        aimed = true
      }
      if (aimed && !animBusyRef.current
          && (!saved.desk || restoreDraftDeskKeyboard(viewportRef.current, saved.desk))) {
        draftReturn.current = null
        return
      }
      frame = requestAnimationFrame(restore)
    }
    frame = requestAnimationFrame(restore)
    return () => cancelAnimationFrame(frame)
  }, [draft, centerOn, fitAll, animateTo])
  // A plain click away cancels; panning and the draft's permissions/modal
  // controls remain usable. All cancellation routes share the same return.
  useEffect(() => {
    if (!draft) return
    const root = viewportRef.current, doc = root?.ownerDocument
    if (!root || !doc) return
    let down: { x: number; y: number } | null = null
    const outside = (event: PointerEvent) => {
      const el = event.target as Element | null
      return el && root.contains(el) && !el.closest(
        '.sq.draft, .overlay, .ctxmenu, .hsof, button, input, textarea, select, a')
    }
    const press = (event: PointerEvent) => {
      down = event.button === 0 && outside(event) ? { x: event.clientX, y: event.clientY } : null
    }
    const release = (event: PointerEvent) => {
      const from = down
      down = null
      if (from && outside(event) && Math.hypot(event.clientX - from.x, event.clientY - from.y) < 3)
        cancelDraft()
    }
    doc.addEventListener('pointerdown', press, true)
    doc.addEventListener('pointerup', release, true)
    return () => {
      doc.removeEventListener('pointerdown', press, true)
      doc.removeEventListener('pointerup', release, true)
    }
  }, [draft, cancelDraft])
  const spawn = (parentId: string, tier: string) => {
    if (parentId === USER) firstUseToken(slug)
    openDraft({ parent: parentId === USER ? null : parentId, tier })
  }
  // F-03: hire a COWORKER — same superior, placed to the chosen side of the
  // anchor. Top-level agents side-hire more top-levels (parent is the user).
  const ringSide = (n: CanvasNode, side: 'left' | 'right') => {
    const up = !n.parent || n.parent === USER ? vroot : map.get(n.parent)
    const sibs = (up?.children ?? []).map((c) => c.id).filter((k) => targetRef.current.has(k))
    return ringInsertSide(side, n.id, sibs, targetRef.current, chartLayout === 'circular')
  }
  const spawnBeside = (n: CanvasNode, tier: string, side: 'left' | 'right') => {
    const pin = ringSide(n, side)
    openDraft({ parent: !n.parent || n.parent === USER ? null : n.parent, tier,
               beside: { anchor: n.id, side: pin } })
  }
  // FR-25: insert a SUPERIOR — hired under the anchor's own superior (the
  // exact parent resolution spawnBeside uses); the hire op carries the anchor
  // and the server splices atomically (hire + ordinal pin + move, one save).
  // The draft meanwhile WRAPS the anchor in the preview tree (withDraftTree),
  // so the form already sits in the final shape and confirm causes no reflow.
  const spawnAbove = (n: CanvasNode, tier: string) => {
    openDraft({ parent: !n.parent || n.parent === USER ? null : n.parent, tier,
               above: { anchor: n.id } })
  }
  // A project made by hand opens a DRAFT project card where it will go, which
  // the camera walks to, exactly like a manual hire (user 2026-10-17 19:14Z):
  // under a node (the bottom token, "New project…"), beside it (a side
  // token) or above it, holding it (the top token).
  const spawnProject = (parentId: string) =>
    openDraft({ parent: parentId === USER ? null : parentId, tier: PROJECT_DRAFT, project: true })
  const spawnProjectAt = (n: CanvasNode, edge: 'b' | 'l' | 'r' | 't') => {
    if (edge === 'b') return spawnProject(n.id)
    const parent = !n.parent || n.parent === USER ? null : n.parent
    openDraft(edge === 't'
      ? { parent, tier: PROJECT_DRAFT, project: true, above: { anchor: n.id } }
      : { parent, tier: PROJECT_DRAFT, project: true, beside: { anchor: n.id, side: ringSide(n, edge === 'l' ? 'left' : 'right') } })
  }
  const confirmProjectDraft = (name: string, description: string, settings?: import('../types').ProjectPolicySettings) => {
    if (!draft?.project || pendingProjectRef.current) return
    const request = { draft, slug }
    pendingProjectRef.current = request
    setPendingProject(request)
    const ownsDraft = () => pendingProjectRef.current === request
      && draftRef.current === request.draft && draftOrgRef.current === request.slug
    const [create, reorder] = projectDraftSteps(draft, name, description, settings)
    op(create!)
      .then((r) => {
        const born = typeof r?.node === 'string' && r.node ? r.node : String(create!.name)
        // A cancelled/replaced draft or another org owns its own fields and
        // camera. Only the submitting draft can hand its position to this card.
        if (ownsDraft()) {
          const ds = springs.current.get(DRAFT)
          if (ds) { seedRef.current.set(born, { x: ds.x, y: ds.y, at: performance.now() }); wakeSprings() }
          draftOrigin.current = null
          draftReturn.current = null
          if (draftTimer.current !== null) clearTimeout(draftTimer.current)
          draftTimer.current = null
          pendingProjectRef.current = null
          setPendingProject(null)
          draftRef.current = null
          setDraftForm(null)
          setDraft(null)
        }
        if (draftOrgRef.current === request.slug) toast([`project ${born} created`])
        // a side token's ordering, best-effort like a side hire's
        if (reorder) void op({ ...reorder, node: born }).catch(() => undefined)
      })
      .catch(() => {
        // `op` toasts the refusal; only its still-current form can retry.
        if (!ownsDraft()) return
        pendingProjectRef.current = null
        setPendingProject(null)
      })
  }
  const confirmDraft = (name: string, grant: number, charter: string,
    scope: DraftScope | null) => {
    if (!draft || pendingHireRef.current) return
    // only a metered key can run the model: no hire goes out naming nothing
    if (hireAwaitsAccount(slug, draft.tier, tree.default_account, scope?.account)) { toast([chooseAccountText(draft.tier)]); return }
    const point = springs.current.get(DRAFT) ?? targetRef.current.get(DRAFT)
    if (!point) return
    // the hired name stands for the card until the response names it, unless
    // a card already has that name (then only the response can say which)
    const pending = { slug, pos: { x: point.x, y: point.y }, ...(map.has(name) ? {} : { name }) }
    pendingHireRef.current = pending
    setPendingHire(pending)
    // a model the login a no-account hire lands on cannot run goes to an
    // account that can (`hireAccount`); the form's own choice comes first
    const museAccount = scope?.account === undefined
      ? hireAccount(slug, draft!.tier, tree.default_account) : undefined
    const hireBody: Parameters<OpFn>[0] = { op: 'hire', parent: draft!.parent, tier: draft!.tier, grant, name,
         ...newHirePlacement(!!(draft.beside || draft.above)),
         ...(museAccount ? { account: museAccount } : {}),
         charter: charter?.trim() || undefined,
         // FR-25: the anchor rides the hire op — the SERVER splices the new
         // node in as its superior atomically (one save, one broadcast), so
         // the old client-chained hire→move two-step (and its half-done
         // failure mode) is gone
         above: draft!.above?.anchor,
         // pre-hire permissions (user spec): staged in the draft's modal,
         // applied atomically WITH the hire — effort included (review: the
         // old post-hire /scope call's failure was swallowed silently)
         ...(scope ? {
           ...(!draft!.above ? { add_dirs: scope.add_dirs, tools: scope.tools,
             raise_tools: raiseTools(scope.raise ?? [], scope.tools),
             org_visibility: scope.org_visibility, permission_mode: scope.permission_mode } : {}),
           effort: scope.effort || undefined, team_charter: scope.team_charter,
           model_version: scope.model_version, session: scope.session, peer_mail: scope.peer_mail,
           account_fallback: scope.account_fallback, fast_mode: scope.fast_mode,
           auto_cheap_compact: scope.auto_cheap_compact,
           ...(scope.prefer_reserve === undefined ? {} : { prefer_reserve: scope.prefer_reserve }),
           ...(scope.account !== undefined ? { account: scope.account } : {}),
           // the Harness row's choice pins the new seat (USER 2026-10-30 "fix both yes")
           ...draftHarness(scope, draft!.tier),
         } : {}) }
    const steps: Record<string, unknown>[] = [{ ...hireBody }]
    if (draft?.above) {
      steps[0]!.hire_type = 'superior'; steps[0]!.target = draft.above.anchor
      // The operation endpoint consumes `above`; target is the agent-tool
      // shape, and a gesture forwards its steps without that translation.
    }
    if (draft?.beside) steps.push({ op: 'reorder', node: '$0.node',
      ...(draft.beside.side === 'left' ? { before: draft.beside.anchor } : { after: draft.beside.anchor }) })
    const hired = tree.undo_history
      ? userGesture(slug, steps, `Hire ${tierLabel(draft!.tier)}`).then((r): OpResult => ({ ...(r.results?.[0] ?? {}), history_entry: r.history_entry }))
      : op(hireBody)
    hired
      .then((r) => {
        // still waiting for the card, or the feed brought it first (the swap is
        // done; the rest below is still this hire's); otherwise the org changed
        const waiting = pendingHireRef.current === pending
        if (!waiting && !arrivedHires.current.has(pending)) return
        // the real card replaces the draft IN PLACE — seed its birth position
        // from the draft's spring. Via seedRef, NOT a direct springs.set: the
        // reaper deletes unknown-id springs every tick, and the refreshed tree
        // (which makes the id known) lands frames after this response — a
        // direct set died instantly and the node glided in from its parent
        const ds = waiting ? pending.pos : null
        // (typeof-narrows the op result's open dict: hire returns {node: str})
        const born = r?.node
        if (typeof born === 'string' && born) firstUseHired(slug, born)
        // Quick chat follows the last hire made by hand: model, superior and
        // (when this draft picked one) effort. An `above` insertion's
        // superior is the anchor's own, which is what `parent` already holds.
        if (typeof born === 'string' && born) rememberHire(slug, { tier: draft!.tier,
          superior: draft!.parent ?? null, effort: scope?.effort || undefined })
        if (typeof born === 'string' && born && ds) {
          seedRef.current.set(born, { x: ds.x, y: ds.y, at: performance.now() })
          wakeSprings()
        }
        // user feature 2026-08-26: initializing an agent walks you to its
        // desk. A hire is only half the gesture — the agent sits idle until
        // someone messages it, and the desk is where that message is typed;
        // the draft form used to leave you at overview zoom with the new card
        // among its siblings and no way in but a second click.
        // Deliberately armed HERE and not off the tree refresh: this fires for
        // hires made in THIS browser only. An agent hiring its own subordinate
        // arrives by the same broadcast, and yanking the camera across the org
        // for something the user did not initiate is a different feature.
        if (typeof born === 'string' && born && hireAutoFocusOn()) {
          hireDeskRef.current = { id: born, at: performance.now() }
          wakeSprings()
        }
        // F-03: pin the ordering the side chip promised. Best-effort — the
        // hire itself already succeeded, and reorder is cosmetic (its own
        // ruling); a failure leaves the hire appended at the end.
        const beside = draft?.beside
        if (typeof born === 'string' && born && beside && !tree.undo_history) {
          void reorderNode(slug, born, beside.side === 'left'
            ? { before: beside.anchor } : { after: beside.anchor })
            .catch(() => {})   // the broadcast refetch shows the final order
        }
        // (FR-25's splice needs nothing here anymore — it happened inside
        // the hire op itself, atomically; the broadcast refetch already
        // carries the final shape, which the draft was previewing in place)
        if (typeof born !== 'string' || !born) throw new Error('Hire returned no node identity')
        if (waiting) setPendingHire({ ...pending, id: born })
        if (typeof born === 'string' && born && r.history_entry) {
          toast([`hired ${born}`, ...formatOpWarnings(r)], historyUndo(slug, r))
        }
      }).catch((e: Error) => {
        if (pendingHireRef.current !== pending) return
        pendingHireRef.current = null
        setPendingHire(null)
        toast([`hire failed: ${e.message}`])
      })
  }

  // the eye's bar on hover. Every credit in circulation is, recursively,
  // either locked in some live node's SEAT or sitting FREE in some node's
  // grant (committed grants just contain the child's seat+free again) — so
  // circulation = Σ seats + Σ free, and those are the honest labels.
  // D-125 ②: at compact the watchdog chips leave the map; owners carry the
  // count as a dot and the sheet header lists them
  const dogsByOwner = useMemo(() => {
    const out: Record<string, { total: number; oneShot: number }> = {}
    for (const w of tree.watchdogs ?? []) {
      const own = out[w.owner] ?? { total: 0, oneShot: 0 }
      own.total += 1
      if (w.once) own.oneShot += 1
      out[w.owner] = own
    }
    for (const [owner,count] of Object.entries(tree.watchdog_counts ?? {})) out[owner] = {total:count.total,oneShot:count.one_shot}
    return out
  }, [tree.watchdogs,tree.watchdog_counts])
  // the slots each agent holds: its card's slot chips
  const slotsByHolder = useMemo(() => {
    const out: Record<string, SlotLease[]> = {}
    for (const l of tree.slot_leases ?? []) (out[l.agent] ??= []).push(l)
    return out
  }, [tree.slot_leases])

  const orgStats = useMemo(() => {
    let free = 0
    const walk = (n: TreeNode) => {
      // (const extraction: `free` is null on non-live nodes — ledger.py:2524)
      const f = n.free
      if (n.state === 'live' && f != null && f > 0) free += f
      n.children.forEach(walk)
    }
    tree.roots.forEach(walk)
    const circ = tree.audit?.top_level_holds ?? 0
    return { circ, seats: circ - free, free }
  }, [tree])

  // The office border is an organization-wide signal: only the authoritative
  // org killswitch may activate it. Individual `halt` records stay local to
  // their own cards, while `killswitched` separately drives the org cascade.
  const redAlert = !!tree.killswitch

  // ⚠ THE DESK'S CORNER BUTTONS GET THE SHELL'S OWN OPENERS, NOT COPIES. These
  // are literally the callbacks the agent's context menu is handed a few
  // hundred lines above (`trayRowMenu`, and the card's own props below), so
  // The modal button and canonical menu share one activation route. Pin and
  // pop-out use its ensure-open form — see canvas/panelcorner.tsx.
  // `open` follows the kind's placement for a target never placed; `show`
  // is the corner's pin / pop-out, which places the window at the tab itself
  const agentSurfaceRoutes = useMemo((): AgentSurfaceRoutes => {
    const route = (place: boolean) => (kind: AgentPanelKind, id: string) => {
      if (kind === 'agent-gallery') openReader(id, { keepOpen: true, place })
      else if (kind === 'agent-docket') openAgentDocket(id, { keepOpen: true, place })
      else if (kind === 'project-slots') openProjectSlots(id, place)
      else if (kind === 'project-listeners') openProjectListeners(id, place)
      else (kind === 'agent-team' ? openTeam : openInbox)(id, { ensureOpen: true, place })
    }
    return { open: route(true), show: route(false), settings: toggleConfig,
      lineage: (id) => toggleLineage(id) }
  }, [openReader, openAgentDocket, openProjectSlots, openProjectListeners, openTeam, openInbox, toggleLineage, toggleConfig])
  // every desk's watchdog cards open the SAME modal the satellite chip does
  // (canvas/deskdogs.tsx)
  // Stable per-card callbacks and cached immutable positions/project-facts so
  // React.memo(NodeSquare / ProjectSquare) skips re-renders on pan, hover, and
  // unrelated agent updates.
  const cardOpsRef = useRef({
    setRetiredOpen, toggleFold, pinDesk, showPin, vpSizeNow, spawn, spawnBeside,
    spawnAbove, spawnProject, spawnProjectAt, toggleConfig, openInbox, toggleLineage,
    openTeam, openAgentDocket, centerOn, dismissRetiredAgent, openProjectDesk,
    setNodeInboxFolder, slug, map, startNodeDrag, moveNodeDrag, endNodeDrag, abortNodeDrag,
  })
  cardOpsRef.current = {
    setRetiredOpen, toggleFold, pinDesk, showPin, vpSizeNow, spawn, spawnBeside,
    spawnAbove, spawnProject, spawnProjectAt, toggleConfig, openInbox, toggleLineage,
    openTeam, openAgentDocket, centerOn, dismissRetiredAgent, openProjectDesk,
    setNodeInboxFolder, slug, map, startNodeDrag, moveNodeDrag, endNodeDrag, abortNodeDrag,
  }
  const stableDragStart = useCallback((e: React.PointerEvent<HTMLDivElement>, id: string) => cardOpsRef.current.startNodeDrag(e, id), [])
  const stableDragMove = useCallback((e: React.PointerEvent<HTMLDivElement>, id: string) => cardOpsRef.current.moveNodeDrag(e, id), [])
  const stableDragEnd = useCallback((e: React.PointerEvent<HTMLDivElement>, id: string, node: CanvasNode, focused: boolean) => cardOpsRef.current.endNodeDrag(e, id, node, focused), [])
  const stableDragCancel = useCallback((e: React.PointerEvent<HTMLDivElement>, id: string) => cardOpsRef.current.abortNodeDrag(e, id), [])
  const cardHandlersRef = useRef(new Map<string, {
    onRetired: () => void
    onToggleFold: () => void
    onPin: () => void
    onShowPin: () => void
    onSpawn: (t: string) => void
    onSpawnSide: (t: string, side: 'left' | 'right') => void
    onSpawnTop: (t: string) => void
    onConfig: (keepOpen?: boolean) => void
    onInbox: (keepOpen?: boolean) => void
    onProjectInbox: (keepOpen?: boolean, folder?: string) => void
    onLineage: (keepOpen?: boolean) => void
    onTeam: (keepOpen?: boolean) => void
    onDocket: (keepOpen?: boolean) => void
    onTeamDocket: (keepOpen?: boolean) => void
    onRecenter: () => void
    onNewProject: () => void
    onNewProjectAt: (edge: 'b' | 'l' | 'r' | 't') => void
    onOpenProjectTemp: () => void
    onPopoutProject: () => void
    onDismiss: () => void
  }>())
  const handlersFor = (id: string) => {
    let h = cardHandlersRef.current.get(id)
    if (!h) {
      h = {
        onRetired: () => cardOpsRef.current.setRetiredOpen(id),
        onToggleFold: () => cardOpsRef.current.toggleFold(id),
        onPin: () => { cardOpsRef.current.pinDesk(id) },
        onShowPin: () => cardOpsRef.current.showPin(cardOpsRef.current.slug, id, cardOpsRef.current.vpSizeNow()),
        onSpawn: (t) => cardOpsRef.current.spawn(id, t),
        onSpawnSide: (t, side) => { const n = cardOpsRef.current.map.get(id); if (n) cardOpsRef.current.spawnBeside(n, t, side) },
        onSpawnTop: (t) => { const n = cardOpsRef.current.map.get(id); if (n) cardOpsRef.current.spawnAbove(n, t) },
        onConfig: (keepOpen) => cardOpsRef.current.toggleConfig(id, keepOpen),
        onInbox: (keepOpen) => cardOpsRef.current.openInbox(id, { ensureOpen: keepOpen }),
        onProjectInbox: (keepOpen, folder) => {
          if (folder) cardOpsRef.current.setNodeInboxFolder((f) => ({ agent: id, folder, seq: (f?.seq ?? 0) + 1 }))
          cardOpsRef.current.openInbox(id, { ensureOpen: keepOpen })
        },
        onLineage: (keepOpen) => cardOpsRef.current.toggleLineage(id, keepOpen),
        onTeam: (keepOpen) => cardOpsRef.current.openTeam(id, { ensureOpen: keepOpen }),
        onDocket: (keepOpen) => cardOpsRef.current.openAgentDocket(id, { keepOpen }),
        onTeamDocket: (keepOpen) => cardOpsRef.current.openAgentDocket(id, { team: true, keepOpen }),
        onRecenter: () => cardOpsRef.current.centerOn(id),
        onNewProject: () => cardOpsRef.current.spawnProject(id),
        onNewProjectAt: (edge) => { const n = cardOpsRef.current.map.get(id); if (n) cardOpsRef.current.spawnProjectAt(n, edge) },
        onOpenProjectTemp: () => cardOpsRef.current.openProjectDesk(id),
        onPopoutProject: () => cardOpsRef.current.openProjectDesk(id, true),
        onDismiss: () => cardOpsRef.current.dismissRetiredAgent(id),
      }
      cardHandlersRef.current.set(id, h)
    }
    return h
  }
  const posCacheRef = useRef(new Map<string, Pt>())
  const stablePos = (id: string, p: Pt): Pt => {
    const c = posCacheRef.current.get(id)
    if (c && c.x === p.x && c.y === p.y) return c
    const next = { x: p.x, y: p.y }
    posCacheRef.current.set(id, next)
    return next
  }
  const liveListeners = useMemo(() => listenersLive(map), [map])
  const projectMetaCacheRef = useRef(new Map<string, {
    sig: string
    facts: ReturnType<typeof projectHeaderFacts>
    tabs: ProjectDeskTab[]
  }>())
  const stableProjectMeta = (n: CanvasNode) => {
    const facts = projectHeaderFacts(n, tree, liveListeners)
    const tabs = projectDeskTabs(n, map)
    const sig = JSON.stringify([facts, tabs])
    const prev = projectMetaCacheRef.current.get(n.id)
    if (prev && prev.sig === sig) return prev
    const next = { sig, facts, tabs }
    projectMetaCacheRef.current.set(n.id, next)
    return next
  }
  useEffect(() => {
    for (const id of cardHandlersRef.current.keys()) if (!map.has(id)) cardHandlersRef.current.delete(id)
    for (const id of posCacheRef.current.keys()) if (!map.has(id)) posCacheRef.current.delete(id)
    for (const id of projectMetaCacheRef.current.keys()) if (!map.has(id)) projectMetaCacheRef.current.delete(id)
  }, [map])

  const deskDogs = useMemo((): DeskDogs => ({ org: slug, dogs: tree.watchdogs ?? [], counts: tree.watchdog_counts, slotLeases: tree.slot_leases ?? [], open: (id, dog) => routeDog(id, false, dog) }),
    [slug, tree.watchdogs, tree.watchdog_counts, tree.slot_leases, routeDog])

  // ------------------------------------------------------ wires, one list
  // Every wire the org view draws, in paint order, built from exactly the
  // inputs the SVG layer always read. BOTH renderers draw this same list: the
  // SVG layer (fallback) turns each entry back into the path it used to write
  // inline, and the WebGL2 layer (canvas/glwires.ts) uploads it. Keys, classes
  // and the audience draw-in/out bookkeeping are unchanged from the inline form.
  const wires: Wire[] = []
  // an agent's several lines to one project (its audience, its fair-queue
  // listener, its slot) run side by side, never on one another (user
  // 2026-10-18, with the slots mockup): one lane offset per line
  const isProjectId = (p: string) => map.get(p)?.kind === 'project'
  // a retired agent's paused listeners draw no line (listenersLive)
  const ownerLive = listenersLive(map)
  const fqLinks = fairQueueLinks(tree.watchdogs ?? [], isProjectId, ownerLive)
  const slLinks = slotLinks(tree.watchdogs ?? [], tree.slot_leases ?? [], isProjectId)
  const lsLinks = listenerLinks(tree.watchdogs ?? [], isProjectId, ownerLive)
  const lanes = projectLineLanes([
    ...audLines.filter((a) => isProjectId(a.grantor) !== isProjectId(a.grantee))
      .map((a): ProjectLine => ({ key: 'a' + a.grantor + '→' + a.grantee, agent: a.grantor, project: a.grantee })),
    ...fqLinks.map((l): ProjectLine => ({ key: l.key, agent: canvasOwner(l.owner), project: l.project })),
    ...slLinks.map((l): ProjectLine => ({ key: l.key, agent: canvasOwner(l.owner), project: l.project })),
    ...lsLinks.map((l): ProjectLine => ({ key: l.key, agent: canvasOwner(l.owner), project: l.project })),
  ])
  const shifted = (key: string, s: Seg): Seg => {
    const dy = lanes.get(key) ?? 0
    return dy ? { ...s, pts: s.pts.map((p) => ({ x: p.x, y: p.y + dy })) } as Seg : s
  }
  for (const n of map.values()) {
    if (!n.parent || n.isBearerOf || (hidden.has(n.id) && !foldGhosts.current.has(n.id))) continue
    if (!posOf(n.parent) || !posOf(n.id)) continue
    wires.push({ key: n.id, seg: treeSeg(n.parent, n.id), svgOnly: inSameBunch(n.parent, n.id),
      cls: 'edge' + (n.state === 'archived' ? ' faded' : '')
        + (inSameBunch(n.parent, n.id) ? ' project-bunch-edge' : '')
        // dashed on BOTH sides of a draft: its own parent edge, and — for an
        // insert-superior draft, which wraps its anchor — the edge down to the
        // anchor it would adopt
        + (n.state === 'draft' || n.parent === DRAFT ? ' draftedge' : '') })
  }
  for (const [l, r] of peerLinks) {
    if (posOf(l) && posOf(r)) wires.push({ key: 'p' + l + r, seg: peerSeg(l, r), cls: 'edge peer' })
  }
  {
    const nowT = performance.now()
    const anim = audAnimRef.current
    const vpair = (g: string, e: string) =>
      (hidden.get(g) ?? g) + '→' + (hidden.get(e) ?? e)
    const drawn = new Set<string>()   // raw keys rendered this frame
    const drawnV = new Set<string>()  // visual pairs occupied by them
    for (const a of audLines) {
      if (!posOf(a.grantor) || !posOf(a.grantee)) continue
      const k = a.grantor + '→' + a.grantee
      drawn.add(k)
      drawnV.add(vpair(a.grantor, a.grantee))
      const st = anim.get(k)
      let frac: number | undefined
      if (st?.phase === 'in') {
        const t = (nowT - st.t0) / AUD_DUR
        if (t >= 1) anim.delete(k)
        else frac = smooth(Math.max(0, t))   // draw toward the grantee
      }
      wires.push({ key: 'a' + k, seg: shifted('a' + k, audSeg(a.grantor, a.grantee)), frac,
        cls: 'edge aud-line' + (a.grantor === USER ? ' from-user' : '') })
    }
    for (const [k, st] of anim) {
      if (st.phase !== 'out') {
        // an 'in' whose line was collapsed into a pile's single stroke (or
        // filtered out) never renders, so the loop above never reaches its
        // delete — and one live entry keeps the rAF loop repainting the
        // whole canvas forever
        if (!drawn.has(k)) anim.delete(k)
        continue
      }
      const t = (nowT - st.t0) / AUD_DUR
      if (t >= 1 || !posOf(st.grantor) || !posOf(st.grantee)
        // a revoked grant whose visual pair a surviving pile-mate still
        // draws: retracting a stroke over the persistent line is exactly the
        // double-draw this collapse exists to prevent
        || drawnV.has(vpair(st.grantor, st.grantee))) {
        anim.delete(k)
        continue
      }
      wires.push({ key: 'a' + k, seg: shifted('a' + k, audSeg(st.grantor, st.grantee)), frac: 1 - smooth(t),
        cls: 'edge aud-line' + (st.grantor === USER ? ' from-user' : '') })
    }
  }
  for (const n of map.values()) {
    if (!n.isBearerOf) continue
    const a = posOf(n.isBearerOf), b = posOf(n.id)
    if (!a || !b) continue
    wires.push({ key: 't' + n.id, cls: 'edge tether', seg: { kind: 'l', pts: [
      { x: a.x + NODE_W - 10, y: a.y + 8 }, { x: b.x + 10, y: b.y + NODE_H - 8 }] } })
  }
  // FR-18: the watchdog wire — the user's spec verbatim ("connected to their
  // owner with a wire"); the spark rides it on each fire. Hidden at compact
  // with the chips (D-125 ②). A SPENT wire fades on a CSS keyframe clock of
  // its own, which a style probe cannot reproduce, so it stays in SVG.
  const wiredDogOwners = new Set<string>()
  if (!compact && lod !== 'mini') for (const w of tree.watchdogs ?? []) {
    const a = posOf('dog:' + w.id), b = posOf(canvasOwner(w.owner))
    if (!a || !b) continue
    const grouped = (dogsByOwner[w.owner]?.total ?? 0) > WATCHDOG_CARD_LIMIT
    if (grouped && wiredDogOwners.has(w.owner)) continue
    wiredDogOwners.add(w.owner)
    wires.push({ key: 'w' + w.id, svgOnly: !!w.spent, seg: { kind: 'l', pts: [
      { x: a.x + (grouped ? WATCHDOG_GROUP_W : DOG_W) / 2, y: a.y + 4 }, { x: b.x + NODE_W / 2, y: b.y + NODE_H - 8 }] },
      cls: 'edge tether wd'
        + (w.state !== 'armed' && !w.spent ? ' off' : '')
        + (w.once ? ' oneshot' : '')
        + (w.spent ? ' spent' : '') })
  }
  // a fair-queue watcher's line to its project, in its own colour; a paused
  // one dashed and dimmed (user 2026-10-17 22:48Z). It bows out of the owner's
  // right side into the project's, so it never lies on a tree edge.
  // A slot's line takes the same path in amber (the approved mockup's option
  // A): a holder's solid, a waiter's dashed. A lane offset moves a line's ends
  // apart and its bow out by as much, so side-by-side lines nest.
  const bowed = (key: string, who: string, project: string, cls: string) => {
    // the user's registrations (owner "user") leave from the switchboard card
    const owner = canvasOwner(who)
    const a = posOf(owner), b = posOf(project)
    if (!a || !b || owner === project) return
    const ga = sizeOf(owner), gb = sizeOf(project)
    const off = lanes.get(key) ?? 0
    const x1 = a.x + ga.w, y1 = a.y + ga.h / 2 + off
    const x2 = b.x + gb.w, y2 = b.y + gb.h / 2 + off
    const bulge = 48 + Math.abs(y2 - y1) * 0.15 + off
    const far = Math.max(x1, x2) + bulge
    wires.push({ key, cls, seg: { kind: 'c', pts: [
      { x: x1, y: y1 }, { x: far, y: y1 }, { x: far, y: y2 }, { x: x2, y: y2 }] } })
  }
  // A PROJECT-BOUND THREAD DRAWS NOTHING NEW (plan section 4.6): its mail goes where the project's queue and relay
  // lines already run. While its chip is hovered or focused those lines are lit, from the bound project down to
  // the listening workers (hubthreads.ts `threadQueueLinks`; review 2026-12-04, OT-14).
  // (only while that chip is still drawn, and by what the feed says of the thread NOW: a chip that went away under
  // the pointer, at far zoom, folded into "N threads", closed or unbound, fires no leave; review 2026-12-04, OT-23)
  const hotChips = hotThread && !compact && lod !== 'mini' && tree.org_inbox?.enabled !== false && tree.org_inbox?.visible
    ? threadChips(tree.org_inbox) : null
  // the agents a hovered or focused feed chip lights (K32): only while its chip is drawn, by the record NOW
  const feedLit = hotFeed && !compact && lod !== 'mini' && tree.org_inbox?.enabled !== false && tree.org_inbox?.visible
    ? feedLitAgents(tree.org_inbox, hotFeed) : null
  const hotNow = hotThread && hotChips && !hotChips.folded
    ? hotChips.threads.find((t) => threadChipId(t) === threadChipId(hotThread)) ?? null : null
  const hotQueue = hotNow?.binder?.kind === 'project'
    ? threadQueueLinks(hotNow.binder.name, fqLinks, isProjectId) : null
  for (const l of fqLinks) bowed(l.key, l.owner, l.project, 'edge fq-line' + (l.paused ? ' off' : '') + (hotQueue?.has(l.key) ? ' thread-hot' : ''))
  for (const l of slLinks) bowed(l.key, l.owner, l.project, 'edge slot-line' + (l.holding ? '' : ' wait'))
  // a project event listener's cyan line completes the CMY triplet (user
  // 2026-10-19): the listener's solid, its watch's dashed, paused dimmed
  for (const l of lsLinks) bowed(l.key, l.owner, l.project,
    'edge ' + (l.watch ? 'listener-watch-line' : 'listener-line') + (l.paused ? ' off' : ''))
  if ((tree.org_inbox?.enabled !== false && tree.org_inbox?.visible) && posOf(INBOX)) {
    // no box↔eye tether (user revision) — the panel stands alone; only
    // audience lines to its holders. Those connect FACING sides: an agent
    // left of the box joins from its RIGHT side (user spec), an agent right
    // of it from its left.
    // a holder's line solid; a weak link's in long DASHES (USER 2026-11-24 m020bbd1926c3, 2026-11-25 m70add47eb0b6), on the same path
    for (const [h, cls] of orgInboxLines(tree.org_inbox)) {
      if (!map.has(h) || !posOf(h)) continue
      const a = posOf(INBOX)!, b = posOf(h)!
      const ga = sizeOf(INBOX), gb = sizeOf(h)
      const left = (b.x + gb.w / 2) < (a.x + ga.w / 2)
      const x1 = left ? a.x : a.x + ga.w
      const x2 = left ? b.x + gb.w : b.x
      const y1 = a.y + ga.h / 2, y2 = b.y + gb.h / 2
      const bulge = 64 + Math.abs(y2 - y1) * 0.12
      wires.push({ key: (cls.endsWith('weak') ? 'ow' : 'oi') + h, cls, seg: { kind: 'c', pts: [
        { x: x1, y: y1 }, { x: x1 + (left ? -bulge : bulge), y: y1 },
        { x: x2 + (left ? bulge : -bulge), y: y2 }, { x: x2, y: y2 }] } })
    }
    // HUB THREADS (4.9.0). A short tether from each chip up to the tile, as a watchdog chip's to its owner, then
    // the thread lines (hubthreads.ts `threadLines`): chip to binder solid and thinner than the mailbox line, chip
    // to a weak-link agent the same in long dashes. With the chips hidden (far zoom, the compact map) the thin
    // lines run from the tile itself, so the links stay visible.
    const threadFar = compact || lod === 'mini'
    if (!threadFar) {
      const tc = threadChips(tree.org_inbox)
      const a = posOf(INBOX)!, ga = sizeOf(INBOX)
      for (const t of tc.folded ? tc.threads.slice(0, 1) : tc.threads) {
        const id = tc.folded ? THREAD_FOLD : threadChipId(t)
        const p = posOf(id)
        if (!p) continue
        const g = sizeOf(id)
        const cx = p.x + g.w / 2
        wires.push({ key: 'tt:' + id, cls: 'edge tether wd' + (!tc.folded && !t.listening ? ' off' : ''), seg: { kind: 'l', pts: [
          { x: cx, y: p.y + 4 }, { x: Math.min(Math.max(cx, a.x + 8), a.x + ga.w - 8), y: a.y + ga.h - 2 }] } })
      }
      // a feed chip keeps the same short tether to the tile (K32); it draws no line to its subscribers
      const fc = feedChips(tree.org_inbox)
      for (const id of fc.folded ? [FEED_FOLD] : fc.feeds.map(feedChipId)) {
        const p = posOf(id)
        if (!p) continue
        const cx = p.x + sizeOf(id).w / 2
        wires.push({ key: 'tt:' + id, cls: 'edge tether wd', seg: { kind: 'l', pts: [
          { x: cx, y: p.y + 4 }, { x: Math.min(Math.max(cx, a.x + 8), a.x + ga.w - 8), y: a.y + ga.h - 2 }] } })
      }
    }
    for (const l of threadLines(tree.org_inbox, threadFar, INBOX)) {
      if (!map.has(l.to) || !posOf(l.to) || !posOf(l.from)) continue
      const a = posOf(l.from)!, b = posOf(l.to)!
      const ga = sizeOf(l.from), gb = sizeOf(l.to)
      const left = (b.x + gb.w / 2) < (a.x + ga.w / 2)
      const x1 = left ? a.x : a.x + ga.w
      const x2 = left ? b.x + gb.w : b.x
      const y1 = a.y + ga.h / 2, y2 = b.y + gb.h / 2
      const bulge = 64 + Math.abs(y2 - y1) * 0.12
      wires.push({ key: l.key, cls: l.cls, seg: { kind: 'c', pts: [
        { x: x1, y: y1 }, { x: x1 + (left ? -bulge : bulge), y: y1 },
        { x: x2 + (left ? bulge : -bulge), y: y2 }, { x: x2, y: y2 }] } })
    }
  }
  wiresRef.current = wires
  // the classes the GL layer needs a style probe for (hidden `data-glprobe`
  // elements inside the real svg.edges, so the real cascade answers)
  const glProbeClasses = glWires.active
    ? [...new Set(wires.filter(w => !w.svgOnly).map(w => w.cls))].sort() : []

  // Draw the GL layer after EVERY commit, with the view this commit painted.
  // Frames where only sparks move draw through `glDrawRef` from the tick loop
  // instead, and direct-DOM camera glides draw through `glDrawViewRef` with no
  // commit and no wire re-upload at all.
  const activeView = (animBusyRef.current || wheelBusyRef.current) ? viewRef.current : view
  useLayoutEffect(() => {
    committedViewRef.current = activeView
    publishEpicCanvas(wiresRef.current, targetRef.current, sizeOf)
    const layer = glWires.layerRef.current
    if (!glWires.active || !layer) { glDrawRef.current = null; glDrawViewRef.current = null; return }
    const svg = edgesSvgRef.current
    const root = document.documentElement
    const themeSig = [root.className, root.getAttribute('style') ?? '',
      document.body?.className ?? '', svg?.closest('.viewport')?.className ?? '', glWires.themeRev].join('|')
    const cached = glStylesRef.current
    const sameTheme = cached?.sig === themeSig
    const allKnown = sameTheme && glProbeClasses.every(cls => cached.styles.byClass.has(cls))
    if (!allKnown) {
      const base = sameTheme && cached.styles.byClass.size + glProbeClasses.length <= 32 ? cached.styles : null
      const styles = readWireStyles(svg, base)
      if (!styles) { glDrawRef.current = null; glDrawViewRef.current = null; glWires.fail(); return }
      glStylesRef.current = { sig: themeSig, styles }
    }
    const styles = glStylesRef.current!.styles
    const size = glWires.size
    const draw = () => {
      const l = glWires.layerRef.current
      if (!l) return
      l.resize(size.w, size.h, window.devicePixelRatio || 1)
      if (!l.setWires(wiresRef.current, styles)) { glDrawRef.current = null; glDrawViewRef.current = null; glWires.fail(); return }
      refreshSparksRef.current()
      l.draw(committedViewRef.current, sparksRef.current, performance.now())
    }
    glDrawRef.current = draw
    glDrawViewRef.current = (v: View) => {
      const l = glWires.layerRef.current
      if (!l) return
      committedViewRef.current = v
      refreshSparksRef.current()
      l.draw(v, sparksRef.current, performance.now())
    }
    draw()
  })

  return (
    <AgentNavProvider><ObjectNavProvider>
    <OrgKillswitchContext.Provider value={!!tree.killswitch}>
    <ForegroundViewContext.Provider value={tree.foreground}>
    {replaceHolder && createPortal(<InboxReplaceConfirm id={replaceHolder.id} current={replaceHolder.current}
      multi={replaceHolder.multi}
      onConfirm={() => { const id = replaceHolder.id; setReplaceHolder(null); void grantInbox(id) }}
      onWeak={replaceHolder.weakOk ? () => { const id = replaceHolder.id; setReplaceHolder(null); void grantWeak(id) } : undefined}
      onThread={replaceHolder.thread ? () => {
        // the window's Threads tab, with this agent as the new thread's binder: the one form that makes a thread
        const id = replaceHolder.id
        setReplaceHolder(null); setOiThread(null); setOiNewBinder(id); setOiThreadsTab((n) => n + 1)
        toggleOrRaiseModal('org-inbox', true, setOiOpen, slug, true)
      } : undefined}
      threadWhy={replaceHolder.thread?.why}
      close={() => setReplaceHolder(null)} />, surfaceBody)}
    {threadDrop && createPortal(<ThreadDropConfirm id={threadDrop.id} thread={threadDrop.name} replaces={threadDrop.replaces}
      onBind={() => { const d = threadDrop; setThreadDrop(null); void linkThread(d.id, d.project, d.peer, d.name, 'primary') }}
      onWeak={threadDrop.weakOk ? () => { const d = threadDrop; setThreadDrop(null); void linkThread(d.id, d.project, d.peer, d.name, 'weak') } : undefined}
      close={() => setThreadDrop(null)} />, surfaceBody)}
    {/* THE ORG'S ORDINARY THINKING EFFORT, for the non-default effort card on
        the canvas cards and the desk headers. Provided once, here, because
        this subtree contains every mount site of both surfaces — canvas
        cards, the canvas desk, switchboard panels, the mobile sheet and
        pinned desk windows — which is what makes "the two surfaces cannot
        disagree" structural rather than a convention six call sites have to
        keep. The fallback chain is `ledger.Org.effective_effort`'s own: the
        org's override, else what "" resolves to, which the payload ships
        precisely so no UI string hardcodes a level.
        ⚠ RESOLVED BY `resolveOrgDefault`, NEVER BY `||` HERE. The two fields
        are not interchangeable: `||` cannot tell an unset override from an
        unsupported one, so a truthy junk value short-circuits it and takes the
        authoritative fallback with it — which blanked the card for every agent
        in the org rather than degrading (caught in review of the first
        candidate). The resolver mirrors the backend's own clamp instead. */}
    <OrgDefaultEffort.Provider
      value={resolveOrgDefault(tree.default_effort, tree.effort_default)}>
    <AgentSurfaceRoutesProvider value={agentSurfaceRoutes}>
    <TeamListOrder.Provider value={canvasTrayCompare()}>
    <TeamListNavigation.Provider value={goToAgent}>
    <DeskDogsProvider value={deskDogs}>
    <ObjectNavHost org={slug} dogs={tree.watchdogs ?? []} isProject={id=>map.get(id)?.kind==='project'} isNode={id=>map.has(id)} openDog={(id) => routeDog(id, true)}
      openTicket={onWorkItem} openDocument={openDocView} openMail={openMail} focusAgent={goToAgent} toast={toast} />
    <DeskHosts map={map} slug={slug} treeSlug={tree.slug} popoutDesk={node => ({
      node, map, op, slug, toast, compactAt: tree.compact_at,
      maxTop: tree.max_top_grant ?? 1000, pxc: pxPerCredit,
      onMailLink: openMail, onWorkLink: openWork, onOpenDoc: openDocView,
      onJump: centerOn, onConfig: () => toggleConfig(node.id),
      onLineage: () => toggleLineage(node.id),
    })}><AgentNavHost
      map={map} op={op} slug={slug} toast={toast} goTo={goToAgent} build={trayRowMenu} tree={tree}
      providers={providerEntries} accounts={accountPayload}
      defaultEffort={resolveOrgDefault(tree.default_effort, tree.effort_default)} /><div style={freeAnchor ?? undefined} className={'viewport'
      + (tree.headless ? ' headless' : '')
      + (tree.killswitch ? ' killswitched' : '') + (redAlert ? ' redalert' : '')} data-culling={visibleRect ? 'active' : 'unmeasured'} data-pin-org={slug} ref={viewportRef}
      /* ⚠ THE PAN HANDLERS IGNORE THE HIDDEN CANVAS. `visibility: hidden`
         takes the world out of hit-testing, but `.viewport` ITSELF is never
         hidden — it cannot be, the pin layer lives inside it — so a press that
         lands on its background still reaches here. Without this guard a drag
         on the presented view's own backdrop would pan a canvas nobody can
         see, and the camera would have silently moved by the time they came
         back. */
      onPointerDown={worldHidden ? undefined : e => onPointerDown(e, e.currentTarget)}
      onPointerMove={worldHidden ? undefined : onPointerMove}
      /* onPointerCancel routes to onPointerUp, which nulls panRef — correct,
         but it means ANY pointercancel kills the gesture outright. The one
         that used to fire here came from the browser starting a native drag
         of an invisible canvas-wide text selection left behind by the
         previous pan; that is now prevented in CSS, at `.viewport`'s
         user-select rule in styles.css. Read that comment before adding a
         text surface to the canvas. */
      onPointerUp={onPointerUp} onPointerCancel={onPointerUp}
      onContextMenu={worldHidden ? undefined : onCanvasContextMenu}
      onScroll={(e) => {
        // the viewport pans by TRANSFORM only — any native scroll is the
        // browser force-scrolling an overflow:hidden box to reach a focused
        // element (the draft's name input, off-screen when spawning from a
        // desk). A real scrollLeft/Top here shears every screen-space anchor
        // (HUD, tray) off the canvas and corrupts centerOn math; zero it.
        e.currentTarget.scrollLeft = 0
        e.currentTarget.scrollTop = 0
      }}>
      {/* EVERY WORLD CHILD LIVES IN HERE, and the adopted pin layer does not.
          `adoptPinLayer` appends that layer to `.viewport` outside React, so it
          stays a sibling of this wrapper; and the pinned/popped panels written
          below `createPortal` themselves out of this subtree, so `hidden` never
          reaches a window the user placed. Measured, not assumed:
          canvashide-probe.tsx.
          ⚠ `display: contents` — see the `.canvas-world` rule. A wrapper with a
          box would establish a containing block with no definite height and
          collapse `.tray-wrap`, which derives its height from the viewport. */}
      <FirstUseGuide slug={slug} root={viewportRef} hidden={worldHidden || compact} />
      <PhoneCardAfterGuide slug={slug} hidden={worldHidden || compact} />
      <PhonePanelHost defaultOrg={slug} />
      <InviteFileDialogHost defaultOrg={slug} toast={toast} />
      <div ref={worldRef}
        className={'canvas-world' + (worldHidden ? ' canvas-world-hidden' : '')}
        aria-hidden={worldHidden || undefined}>
      {/* the canvas backdrop (canvasbackground.tsx): the original parallax
          dot grid by default, or a Display-settings background theme. It
          keeps this exact slot — first in the world, under `.space`,
          pointer-events none — so nothing about hit-testing, selection or
          the pin layer changes with the theme. */}
      <CanvasBackground view={activeView} viewRef={viewRef} hidden={worldHidden} applyRef={bgApplyRef} />
      {/* WebGL2 wires and sparks (canvas/glwires.ts): screen-space, under
          `.space` exactly where the SVG layer painted, and never a hit target */}
      {glWires.mount && <canvas ref={glWires.canvasRef} className="glwires" aria-hidden="true" />}
      <div ref={spaceRef} className={animBusyRef.current ? (glidingInRef.current ? 'space gliding gliding-in' : 'space gliding') : 'space'} style={{
        width: bounds.w, height: bounds.h,
        transform: `translate(${activeView.x}px, ${activeView.y}px) scale(${activeView.z})`,
        '--invz': Math.min(2.4, Math.max(1 / Z_MAX, 1 / view.z)).toFixed(3),
        // UNCLAMPED counter-scale for the hire chips (user report 2026-08-04:
        // "the chips disappear too soon when zooming out"). The 2.4 clamp let
        // chips shrink with the world below z≈0.42 while the card was still
        // usable; the hire gesture stays screen-constant for as long as the
        // card exists. Other --invz users keep the clamp — a screen-constant
        // badge on a distant card is noise, a screen-constant CONTROL is not.
        '--invzf': Math.max(1 / Z_MAX, 1 / view.z).toFixed(3),
      }}>
        <svg className="edges" ref={edgesSvgRef} width={bounds.w} height={bounds.h}>
          {moveGhost && <MoveGhost point={moveGhost} zoom={view.z} />}
          {nodeDrag.current?.reorder && (!nodeDrag.current.inBunch || rearrangeBunches) && (nodeDrag.current.inBunch
            ? <circle data-project-bunch-insert=""
              data-reorder-before={'before' in nodeDrag.current.reorder.request ? nodeDrag.current.reorder.request.before : undefined}
              data-reorder-after={'after' in nodeDrag.current.reorder.request ? nodeDrag.current.reorder.request.after : undefined}
              cx={nodeDrag.current.reorder.point.x + NODE_W / 2}
              cy={nodeDrag.current.reorder.point.y + NODE_H / 2}
              r={4 / view.z} fill="var(--accent)" pointerEvents="none" />
            : <ReorderMarker slot={nodeDrag.current.reorder}
              eye={chartLayout === 'circular' ? targetRef.current.get(USER) : undefined} zoom={view.z} />)}
          {/* the wire list (built above). Under WebGL2 only `svgOnly` wires
              stay here; otherwise this is the whole layer, as it always was */}
          {wires.map((w) => (glWires.active && !w.svgOnly) ? null
            : <ViewportPath viewport={visibleRect} key={w.key} d={segD(w.seg)}
              pathLength={w.frac !== undefined ? 1 : undefined}
              style={w.frac !== undefined
                ? { strokeDasharray: 1, strokeDashoffset: 1 - w.frac } : undefined}
              className={w.cls} />)}
          {glWires.active
            // style probes: hidden, geometry-free elements with the REAL
            // classes, read by canvas/glwires.ts so the cascade stays the
            // single source of every wire's colour, width, dash and glow
            ? <>
              {glProbeClasses.map((cls) => <path key={'gp:' + cls} data-glprobe={cls}
                className={cls} d="M 0 0" visibility="hidden" />)}
              <circle data-glprobe="@spark" className="spark" r="0" visibility="hidden" />
            </>
            : (refreshSparks(), sparksRef.current).map((sp) => {
              const p = sparkPoint(sp, performance.now())
              if (!intersectsViewport({ x: p.x - 4, y: p.y - 4, w: 8, h: 8 }, visibleRect)) return null
              return <circle key={sp.id} className="spark" cx={p.x} cy={p.y} r="3.4" />
            })}
        </svg>
        {[...map.values()].sort((a, b) => Number(foldGhosts.current.has(b.id)) - Number(foldGhosts.current.has(a.id))).map((n, index) => {   // ghosts first: drawn UNDER the collapsed node they sink into
          const p = posOf(n.id)
          if (!p) return null
          // Keep the single eye (its credit bar extends beyond its card), the draft,
          // focused composer and captured drag alive. Ordinary offscreen cards do not mount.
          if (n.id !== USER && n.id !== DRAFT && n.id !== focusId && n.id !== nodeDrag.current?.id
            && (visibleRect
              ? !intersectsViewport({ ...p, ...sizeOf(n.id) }, visibleRect)
              : index >= UNMEASURED_CARD_LIMIT)) return null
          if (n.id === USER) {
            if (compact) {
              // §5.1: the switchboard is desktop-idea-shaped (N-up parallel
              // desks) — at compact the eye is a plain marker; tapping it
              // opens the user inbox (viewport tap arbitration above)
              return <div key={USER} className="sq user maplod eye-map"
                style={{ transform: `translate(${p.x}px, ${p.y}px)`,
                         width: USER_W, height: USER_H }}>
                <span className="map-name">you</span>
                {(() => {
                  const pip = attentionPip(tree)
                  return pip && <b className={'eye-count' + (pip.urgent ? ' asks' : '')}
                    title={pip.title}>{pip.count}</b>
                })()}
              </div>
            }
            const vp = viewportSize.w > 0 && viewportSize.h > 0
              ? { width: viewportSize.w, height: viewportSize.h }
              : viewportRef.current?.getBoundingClientRect()
            // the eye is the ONLY cell that expands in width to the screen's
            // FULL aspect ratio when focused (user spec — room for the
            // switchboard). The credit bar keeps its normal outboard spot:
            // offscreen at focus, but still rendered — pan sideways and it
            // is there (user ruling; never force it on screen).
            // w14aace89 (user, 2026-09-05): the switchboard must EXPAND ONLY
            // INTO THE FREE RECTANGLE, not merely be centred in it. `eyeW` is
            // the eye cell's real laid-out width, so constraining it here is a
            // LAYOUT change — the switchboard's rendered bounds shrink to the
            // space the pins leave, instead of rendering full-width and having
            // its edges sit underneath a pin.
            // Aspect comes from the region for the same reason focusView fits
            // to the region: the two must agree, or the camera would frame a
            // width the cell does not actually have. No pins => region IS the
            // viewport => identical to the previous expression.
            const eyeReg = vp ? regionOf(vp) : null
            const eyeR = eyeReg && eyeReg.status !== 'blocked' ? eyeReg.rect : null
            // ONE definition, shared with the camera and the focus gate:
            // `eyeWorldW` also guards the divisor (a region thinner than the
            // 48px margin would otherwise hand the layout an Infinity width)
            // and applies the USER_W floor.
            const eyeW = eyeWorldW(eyeR)
            return <UserNode key={USER} pos={p} isDrop={dropId === USER} seats={seats}
              retiredCount={retiredCounts.get(USER)} onRetired={() => setRetiredOpen(USER)}
              codexHire={codexHire} antigravityHire={antigravityHire}
              openrouterHire={openrouterHire} langserverHire={langserverHire} museHire={museHire}
              claudeHire={claudeHire} onNoHarness={onAccounts}
              stats={orgStats}
              pxc={pxPerCredit} zoom={view.z}
              focused={focusId === USER} deskEligible={!worldHidden} eyeW={Math.max(eyeW, USER_W)}
              onFocus={() => centerOn(USER)}
              posX={(id) => posOf(id)?.x ?? 0}
              onJump={(id) => centerOn(id)}
              map={map} op={op} slug={slug} toast={toast}
              /* a pinned agent already has a live chat on screen: the
                 switchboard shows its TAB but no second panel, and the tab
                 raises the existing window (same call the card placeholder
                 makes). User ruling 2026-09-05. */
              pinnedIds={pinnedIds}
              onShowPin={(id) => showPin(slug, id, vpSizeNow())}
              compactAt={tree.compact_at} maxTop={tree.max_top_grant ?? 1000}
              /* the pip is DECIDED HERE and handed down (D-169): asks +
                 urgent mail outrank plain unread, and `asks_open` already
                 covers pending credit requests as well as open questions
                 (adding credit_requests too would double-count). One call,
                 so the eye, the map marker and the chrome bell cannot
                 disagree.
                 ⚠ The eye's ✉ and ⚙ appear only with agent-card shortcuts
                 turned on, and its CONTEXT MENU reaches the same two places
                 either way — that gating is UserNode's, deliberately, so
                 this side stays "here is how to open those things" and does
                 not also have to know when they are on screen. */
              pip={attentionPip(tree)}
              onInbox={(keepOpen) => {
                const nw = tree.user_inbox_newest ?? new Date().toISOString()
                localStorage.setItem('orgtree-inbox-seen-' + slug, nw)
                setInboxSeen(nw)
                onInbox?.(undefined, keepOpen)
              }}
              onGear={onOrgSettings}
              onAgents={(keepOpen) => toggleOrRaiseModal('agent-list', trayOpen, setTrayOpen, slug, keepOpen)}
              onDocket={onDocket} onPresentations={onPresentations}
              onMailLink={openMail} onWorkLink={openWork} onOpenDoc={openDocView}
              /* switchboard panel headers mirror the desk header identically
                 (user spec 2026-08-19): the gen badge and gear in each panel
                 open the same canvas-level lineage/config surfaces */
              onNodeLineage={(id) => toggleLineage(id)} onNodeConfig={toggleConfig}
              onNewProject={() => spawnProject(USER)}
              /* an import with no node above it (canvas/portable.tsx); under a node it is that node's own entry */
              onImport={() => openPortable({ kind: 'import', org: slug, node: null })}
              quickChatDefaults={tree.quick_chat}
              onSpawn={(t) => spawn(USER, t)} />
          }
          if (n.id === DRAFT && draft?.project) {
            return <ProjectDraftNode key={DRAFT} pos={p}
              pending={pendingProject?.draft === draft && pendingProject?.slug === slug}
              onConfirm={confirmProjectDraft} onCancel={cancelDraft} />
          }
          if (n.id === DRAFT && worldHidden) return null
          if (n.id === DRAFT) {
            return <DraftNode key={DRAFT} pos={p} draft={draft!} map={map} seats={seats}
              maxTop={tree.max_top_grant ?? 1000}
              defaultTop={tree.default_top_grant ?? 50} tree={tree}
              zoom={view.z} pxc={pxPerCredit}
              onConfirm={confirmDraft} onCancel={cancelDraft} pending={!!pendingHire}
              onTierChange={tier => setDraft(current => current ? { ...current, tier } : null)}
              hires={{ claudeHire, codexHire, antigravityHire, openrouterHire, langserverHire, museHire }}
              onGrant={setDraftGrant} form={draftForm ?? undefined}
              onFormChange={update => setDraftForm(current => current ? update(current) : current)} />
          }
          if (hidden.has(n.id) && !foldGhosts.current.has(n.id)) return null   // piled-away: no card, no space (a collapsing member is still drawn)
          const pileHere = pileByFront.get(n.id)
          const h = handlersFor(n.id)
          const sp = stablePos(n.id, p)
          const canDismiss = hideRetired && n.state === 'archived' && shownRetired.has(n.id)
          const projFocused = n.id === focusId && !worldHidden && !projectDesks.ids.includes(n.id)
          const projMeta = isProject(n) ? stableProjectMeta(n) : null
          const square = isProject(n)
            ? <ProjectSquare retiredCount={retiredCounts.get(n.id)} onRetired={h.onRetired} fold={foldInfo.get(n.id)} onToggleFold={h.onToggleFold} key={n.id} node={n} pos={sp} lod={lod} slug={slug} toast={toast} op={op}
              zoom={view.z}
              focused={projFocused}
              pinned={pinnedIds.has(n.id)}
              onFocus={h.onRecenter}
              onShowPin={h.onShowPin}
              tree={projFocused ? tree : undefined} map={projFocused ? map : undefined}
              treeRef={treeRef} mapRef={mapRef}
              headerFacts={projMeta!.facts} deskTabs={projMeta!.tabs}
              refs={projFocused ? canvasRefs : undefined} onJump={centerOn}
              onPin={!isMobile ? h.onPin : undefined}
              dragging={nodeDrag.current?.id === n.id && nodeDrag.current!.moved}
              isDrop={dropId === n.id}
              hire={projectHire}
              seats={seats}
              onHire={h.onSpawn}
              onNewProject={h.onNewProject}
              onSpawnSide={h.onSpawnSide}
              onSpawnTop={h.onSpawnTop}
              onNewProjectAt={h.onNewProjectAt}
              onSettings={h.onConfig}
              onInbox={h.onProjectInbox}
              onTeam={h.onTeam}
              onDocket={h.onDocket}
              onOpenDoc={openDocView}
              onOpenGallery={openReader}
              onOpenTemporary={!isMobile ? h.onOpenProjectTemp : undefined}
              onPopout={!isMobile ? h.onPopoutProject : undefined}
              onDismiss={canDismiss ? h.onDismiss : undefined}
              onDragStart={stableDragStart} onDragMove={stableDragMove}
              onDragEnd={stableDragEnd} onDragCancel={stableDragCancel} />
            : <NodeSquare retiredCount={retiredCounts.get(n.id)} onRetired={h.onRetired} fold={foldInfo.get(n.id)} onToggleFold={h.onToggleFold} key={n.id} node={n} pos={sp} lod={lod} focused={n.id === focusId}
              quickChatDefaults={tree.quick_chat}
              deskEligible={!worldHidden}
              pinned={pinnedIds.has(n.id)}
              onPin={!isMobile ? h.onPin : undefined}
              onShowPin={h.onShowPin}
              onOpenTemporary={setTempDeskId}
              dragging={nodeDrag.current?.id === n.id && nodeDrag.current!.moved}
              isDrop={dropId === n.id}
              lit={!!feedLit?.has(n.id)}
              seats={seats} codexHire={codexHire} antigravityHire={antigravityHire}
              openrouterHire={openrouterHire} langserverHire={langserverHire} museHire={museHire}
              claudeHire={claudeHire} onNoHarness={onAccounts}
              map={n.id === focusId ? map : undefined} mapRef={mapRef}
              maxGrant={Math.floor(grantLimits(n, map, { max_top_grant: tree.max_top_grant ?? 1000, cascade_alloc: tree.cascade_alloc !== false }).max)}
              maxGhost={tree.cascade_alloc === false && !isTopLevel(n, map)}
              hasLiveTeam={liveTeamCount(map, n.id) > 0}
              op={op} slug={slug} toast={toast}
              pxc={pxPerCredit} zoom={view.z}
              onSpawn={h.onSpawn}
              onSpawnSide={h.onSpawnSide}
              onSpawnTop={h.onSpawnTop}
              onConfig={h.onConfig}
              onInbox={h.onInbox} onLineage={h.onLineage}
              onTeam={h.onTeam}
              onDocket={h.onDocket}
              onTeamDocket={h.onTeamDocket}
              onOpenDoc={openDocView}
              onOpenAgentGallery={openReader}
              onMailLink={openMail} onWorkLink={openWork}
              onRecenter={h.onRecenter}           /* recenter AND re-zoom to fill */
              onNewProject={h.onNewProject}
              onNewProjectAt={h.onNewProjectAt}
              onJump={centerOn}                   /* F-01 nav chips */
              cascadeAlloc={tree.cascade_alloc !== false}
              maxTop={tree.max_top_grant ?? 1000}
              pile={pileHere} compactAt={tree.compact_at}
              onDragStart={stableDragStart} onDragMove={stableDragMove}
              onDragEnd={stableDragEnd} onDragCancel={stableDragCancel}
              mapMode={compact} dogs={dogsByOwner[n.id]?.total ?? 0}
              oneShotDogs={dogsByOwner[n.id]?.oneShot ?? 0}
              slotHolds={slotsByHolder[n.id]}
              onDismiss={canDismiss ? h.onDismiss : undefined} />
          if (!pileHere) return square
          // the pile's stack layers render BEHIND the front card as real
          // elements (box-shadows can't be clicked): the exposed margin is
          // the hit target that opens the picker, and the whole stack eases
          // outward slightly on hover (user spec). Retired piles and live
          // CROWD piles share the mechanics; the crowd wears a live tint.
          // Project fronts use this same selector, including a bunch's head.
          const pileTotal = pileHere.total ?? pileHere.list.length
          const layers = Math.min(pileTotal - 1, 3)
          const pTitle = pileHere.kind === 'c'
            ? `${pileTotal} teammates stacked — click to choose who's in front`
            : `${pileTotal} retired here — click to choose who's in front`
          return (
            <span key={n.id}>
              <div className={'pile-stack' + (pileHere.kind === 'c' ? ' crowd' : '')}
                style={{ transform: `translate(${p.x}px, ${p.y}px)`,
                         width: NODE_W, height: NODE_H }}>
                {Array.from({ length: layers }, (_, i) => layers - i).map((i) => (
                  <button key={i} className={'pile-layer l' + i}
                    title={pTitle}
                    onPointerDown={(e) => e.stopPropagation()}
                    onClick={(e) => { e.stopPropagation(); setPileOpen(pileHere.key) }} />
                ))}
                <button className="pile-count"
                  title={pTitle}
                  onPointerDown={(e) => e.stopPropagation()}
                  onClick={(e) => { e.stopPropagation(); setPileOpen(pileHere.key) }}>
                  {pileTotal}</button>
              </div>
              {square}
            </span>
          )
        })}
        {/* Root retirees belong to the org, whose eye has no header-badge
            list. Keep that entry reachable; node retirees live in their headers. */}
        {!(hideRetired && lod === 'mini') && (retiredCounts.get(USER) ?? 0) > 0 && posOf(USER) && (
          // External root satellite: above resting cards (1), below the eye's
          // focused/hover hire controls (5/6). The former inset-bunch layer 7
          // covered the eye's provider rows; node badges now live in headers.
          <div className="root-retired-list" style={{ pointerEvents: 'none', position: 'absolute', zIndex: 2,
            transform: `translate(${posOf(USER)!.x + 6}px, ${posOf(USER)!.y + sizeOf(USER).h + 4}px)` }}>
            <RetiredBadge parent={USER} count={retiredCounts.get(USER)!} />
          </div>)}
        {/* FR-18: watchdog chips — tiny satellite cards beside their owner
            (the user's spec: named; click for the detail + sent-events
            panel). Not agents: no chrome beyond name + state glyph.
            D-125 ②: HIDDEN at compact — 7px names are illegible and 50×26
            untappable at any phone-fitting zoom; the owner card carries a
            count-dot and the sheet header carries the list. */}
        {!compact && lod !== 'mini' && <WatchdogCanvasCards dogs={tree.watchdogs ?? []} counts={tree.watchdog_counts} org={slug}
          position={id=>posOf('dog:'+id)} visible={(owner,p)=>!hidden.has(owner)&&intersectsViewport(p,visibleRect)}
          onOpen={(id, dog) => routeDog(id, false, dog)}/>}
        {/* HUB THREADS (4.9.0): one chip per open, linked thread under the org mailbox tile, built like a watchdog
            chip and hidden with them at far zoom, where the thread lines run from the tile instead.
            An agent or a project dragged onto a chip is linked to that thread (dropTargetAt, moveNodeDrag's hint,
            endNodeDrag; hubthreads.ts `threadChipDropAction` and `threadDropHint` hold the decision). */}
        {!compact && lod !== 'mini' && tree.org_inbox?.enabled !== false && tree.org_inbox?.visible && posOf(INBOX) && (
          <HubThreadChips org={slug} inbox={tree.org_inbox} position={posOf} dropId={dropId} dropHint={threadHint}
            onHot={setHotThread}
            onFold={() => { setOiThread(null); setOiNewBinder(null); setOiThreadsTab((n) => n + 1); toggleOrRaiseModal('org-inbox', true, setOiOpen, slug, true) }} />
        )}
        {/* MAIL HUB FEEDS (4.14.0; design 6.4, K32): one chip per subscribed feed, in the same rows after the thread
            chips, hidden at far zoom as they are. Its click opens the Feeds tab; pointer over or focus lights its
            subscribers; no lines to them and no drop (feedchips.tsx). */}
        {!compact && lod !== 'mini' && tree.org_inbox?.enabled !== false && tree.org_inbox?.visible && posOf(INBOX) && (
          <HubFeedChips org={slug} inbox={tree.org_inbox} position={posOf} onHot={setHotFeed}
            onFold={() => { setOiThread(null); setOiFeed(null); setOiFeedsTab((n) => n + 1); toggleOrRaiseModal('org-inbox', true, setOiOpen, slug, true) }} />
        )}
        {(tree.org_inbox?.enabled !== false && tree.org_inbox?.visible) && posOf(INBOX) && (
          <div className={'sq orginbox' + (lod === 'mini' ? ' orginbox-far' : '') + (dropId === INBOX ? ' drop' : '')
            // the thread chips sit right under the tile: the drop note is drawn above it then, not over them
            + (!compact && lod !== 'mini' && (threadChips(tree.org_inbox).threads.length > 0 || feedChips(tree.org_inbox).feeds.length > 0) ? ' hint-above' : '')}
            data-drop-hint={dropId === INBOX && inboxHint ? inboxHint : undefined}
            style={{
              transform: `translate(${posOf(INBOX)!.x}px, ${posOf(INBOX)!.y}px)`,
              width: USER_W, height: INBOX_H,
            }}
            title={orgInboxTileTitle(tree.org_inbox?.acting)}
            aria-label="org mailbox"
            onPointerDown={(e) => e.stopPropagation()}
            onClick={() => {
              toggleOrRaiseModal('org-inbox', oiOpen, setOiOpen, slug)
            }}>
            {/* failover: who acts as the holder, above the tile (its body has a fixed height) */}
            {orgInboxActingLine(tree.org_inbox?.acting) && <div className="oi-acting">{orgInboxActingLine(tree.org_inbox?.acting)}</div>}
            {lod === 'mini' ? <PublicIcon className="oi-far-icon" fontSize="inherit" /> : <>
            <div className="oi-head">
              {/* the label is its own element so it can ELLIPSIS instead of
                  wrapping. As a bare text node it was an anonymous flex item
                  that wrapped to two lines the moment the unread badge
                  competed for width — measured 13.5px → 25.5px — which
                  flex-shrank .oi-last to 2.3px inside the fixed-height tile
                  and clipped the last recipient (user bug 2026-08-07) */}
              <PublicIcon fontSize="inherit" />
              <span className="oi-title">org mailbox</span>
              {(() => {   // F-06: hub connectivity at a glance on the mailbox
                const hubs = (tree.net?.hubs ?? [])
                  .filter((h) => h.enabled && !h.hidden)
                if (!hubs.length) return null
                const up = hubs.filter((h) => h.connected).length
                const cls = up === hubs.length ? ' ok' : up > 0 ? ' mix' : ''
                return <span className={'oi-dot' + cls}
                  title={hubs.map((h) => `${h.name || h.address}: `
                    + (h.connected ? `connected, hub version ${h.version || 'unknown'}` : h.error || 'connecting…'))
                    .join(' · ')} />
              })()}
              {/* NO unread badge here (user 2026-08-10). Org-mailbox mail is
                  addressed to the ORGANIZATION and answered by its agents —
                  the user is not its reader. An unread count asks them to
                  clear something that was never theirs to clear, which is a
                  standing obligation invented by the UI. The tile still shows
                  the last correspondent and opens on click, so nothing is
                  hidden; only the demand is gone. The `unread` field itself
                  stays — the server and the agents use it. */}
            </div>
            <div className="oi-last">
              {(() => {
                const e = tree.org_inbox.entries?.[tree.org_inbox.entries.length - 1]
                if (!e) return 'no mail yet'
                return `${e.dir === 'in' ? '⭠' : '⭢'} ${e.peer.replace(/^@/, '')}`
              })()}
            </div>
            </>}
          </div>
        )}
      </div>
      {/* stop pointerdown: the viewport's pan pointer-capture retargets clicks
          and silently kills these buttons */}
      {/* FR-3: desks PINNED TO SCREENSPACE — a screen-space sibling of
          .space, like the HUD below, so pan and zoom cannot touch it by
          construction. Rendered only once `tree` and `slug` agree: in the
          org-switch props window the pins are the new org's and `map` is
          still the old org's. Desktop only (see `pinnedIds`). */}
      {!isMobile && tree.slug === slug && (
        <PinLayer slug={slug} map={map} viewportRef={viewportRef}
          targetOf={cardRectOf} op={op} toast={toast}
          compactAt={tree.compact_at} maxTop={tree.max_top_grant ?? 1000}
          pxc={pxPerCredit} onMailLink={openMail} onWorkLink={openWork} onOpenDoc={openDocView}
          onLineage={(id) => toggleLineage(id)} onConfig={toggleConfig} onJump={centerOn}
          onShowOnCanvas={showOnCanvas}
          projectDesk={projectDeskOf} attention={attentionPanel}
          onDismiss={(id) => hideRetired && mapRef.current.get(id)?.state === 'archived'
            && shownRetired.has(id) ? dismissRetiredAgent(id) : undefined} />
      )}
      {/* nav cluster (user spec): bottom-LEFT beside the agents tray, so
          every zoom target lives in one stack — ordered top to bottom:
          switchboard · full view · zoom in · zoom out */}
      {canvasMenu.node}
      <div ref={zoomHudRef} className="zoomhud" onPointerDown={(e) => e.stopPropagation()}>
        <button className="hud-eye" title={orgNavigationTooltip(HUD_SWITCHBOARD, 'switchboard')}
          onClick={hudSwitchboard}>
          <svg viewBox="0 0 48 26">
            <path d="M 2 13 C 13 2, 35 2, 46 13 C 35 24, 13 24, 2 13 Z" />
            <circle className="iris" cx="24" cy="13" r="6.5" />
            <circle className="pupil" cx="24" cy="13" r="2.6" />
          </svg>
        </button>
        <button title={orgNavigationTooltip(HUD_FIT, 'fitOrg')} onClick={hudFit}><FullscreenIcon fontSize="inherit" /></button>
        <button title="zoom in" onClick={() => zoomStep(1.3)}><AddIcon fontSize="inherit" /></button>
        <button title="zoom out" onClick={() => zoomStep(1 / 1.3)}><RemoveIcon fontSize="inherit" /></button>
      </div>
      {/* edge jump cards: the focused desk's off-screen coworkers, one per
          side at the neighbor's own elevation (pointerdown stopped — the
          pan pointer-capture would swallow the click, see above) */}
      {/* ⭐ THE CARDS LIVE UNDER THEIR OWN `ObjectMenuBoundary` (docket item
          `open-agent-context-menu-from-floating-neighbor-j`). A marked target
          is only half of it: `contextmenu.tsx` serves the canonical agent menu
          from a BOUNDARY's `onContextMenu`, and these cards are siblings of
          the desk surface rather than descendants of it — they are positioned
          against `.viewport`, while the desk's own targets sit inside
          `movable-events`, which is a boundary (popout.tsx). So marking the
          card without a boundary above it changed nothing: the press still
          reached no handler at all. This is the same component, not a second
          menu — it calls `menu.open`, which does the copy/nav lookup and
          builds the entries from the registry.

          `.edge-jumps` is `display: contents` (styles.css), so the wrapper is
          not a box: the cards stay absolutely positioned against `.viewport`
          exactly as before, and this is the same trick `movable-events` and
          `desk-slot` already use. ⚠ The boundary is what makes the PRIMARY
          CLICK untouched — it listens on `contextmenu` only, and the click
          stays on the card. */}
      <ObjectMenuBoundary className="edge-jumps">
      {edgeJumps.map((e) => (
        <button key={e.n.id}
          /* ⭐ THE CARD NAMES AN AGENT, SO IT CARRIES THAT AGENT'S MENU (docket
             item `open-agent-context-menu-from-floating-neighbor-j`). Both
             attributes, exactly as the desk's own `NavChip` — the other jump
             card — carries them: `data-copy-agent-name` is the copy object,
             and `data-agent-nav` routes the press to the canonical agent menu
             through `agentnav.tsx`'s registry, which OrgCanvas publishes just
             above this tree. Neither was here, so a right-click on a floating
             card raised NOTHING: no copy object for the boundary to draw for
             and no marker for the registry to answer.

             ⚠ AND THIS IS HALF THE FIX, NOT THE WHOLE OF IT — the press also
             needs the `ObjectMenuBoundary` wrapped round these cards above.
             The marker says WHICH AGENT; the boundary is what catches the
             `contextmenu` event. Measured: with this marker and no boundary,
             the card was still inert.

             ⚠ THE MARKER IS WHAT MAKES THIS THE SAME MENU AS EVERYWHERE ELSE,
             not a second one. The card holds no entry list, no labels and no
             gating of its own — `useContextMenu().open` builds it from the
             marker's agent at open time, so this surface cannot drift when a
             source rule changes. The value is `e.n.id`, the agent the PRIMARY
             CLICK jumps to, which is what keeps each card bound to its own
             neighbor rather than to the focused desk. No name-first flag:
             every form reveals its name while hovered (audit #43), so the
             hover is the name-visible variant like desk navigation's. */
          data-copy-agent-name={e.n.id}
          {...agentNavProps(e.n.id)}
          /* the card's whole accent surface — highlight, hover/focus wash,
             the shed-form mail dot and the unread count — wears the JUMP
             TARGET's provider theme, never the focused desk's (user spec
             2026-09-01: a Codex-hosted jump card pointing at a Claude agent
             is Claude orange) */
          className={'edge-jump ' + e.side + ' ej-' + e.form
            + ' prov-' + providerOf(e.n.tier ?? '')
            + (e.band ? ' ej-band' : '')
            + ((e.n.mail_pending ?? 0) > 0 ? ' ej-mail' : '')}
          /* inline because it is data: the window-to-region distance on this
             side, over the stylesheet's 6px (which is the unpinned value) */
          style={{ top: e.y, ...(e.side === 'l' ? { left: e.inset } : { right: e.inset }) }}
          title={`jump to ${e.n.id}`}
          onPointerDown={(ev) => ev.stopPropagation()}
          onClick={() => centerOn(e.n.id)}>
          {e.side === 'l' && <ChevronLeftIcon fontSize="inherit" />}
          <TierChip tier={nodeTierOf(e.n)} agentName={e.n.id} />
          <QueuedModelBadge node={e.n} />
          <span className="ej-name">{e.n.id}</span>
          {e.n.busy && <DestinationBusy tier={e.n.tier} />}
          {(e.n.mail_pending ?? 0) > 0 &&
            <b className={'eye-count prov-' + providerOf(e.n.tier ?? '')}>
              {e.n.mail_pending}</b>}
          {e.side === 'r' && <ChevronRightIcon fontSize="inherit" />}
        </button>
      ))}
      </ObjectMenuBoundary>
      {/* the agent TRAY (user spec): every agent — tier token, name, context
          wheel, working state — in the nodes' own visual language; a row
          click glides to that agent. FR-16 (2026-08-11): listed by HIERARCHY
          — each superior immediately followed by its subtree, indented per
          depth — not by canvas position */}
      <MaybePortal>
      <div ref={trayWrapRef} className="tray-wrap"
        onPointerDown={(e) => e.stopPropagation()}>
        {trayOpen && (
          <PinFrame inline kind="agent-list" title="Agents" panel="tray-panel"
            close={() => setTrayOpen(false)} dialogLabel="Agents"
            headerActions={onActiveAgentsOnly
              ? <ActiveAgentsFilter checked={activeAgentsOnly} onChange={onActiveAgentsOnly} />
              : undefined}>
          <AgentListMenuHost map={map} op={op} slug={slug} toast={toast}
            render={(menu, ask, deskNow) => {
            // FR-16 (user request 2026-08-06): the tray lists by HIERARCHY —
            // every direct report immediately after its superior, indented a
            // step — replacing the old canvas-position sort, which put a
            // child hired far from its parent nowhere near it in the list.
            // Rings already follow tree order counterclockwise. Sorting their
            // siblings by y/x zig-zags across the arc; only rows use position.
            const rows = trayRows(map,
              { archived: trayArch, query: trayQ, activeOnly: activeAgentsOnly, compare: canvasTrayCompare() })
            // the rows themselves are canvas/agenttray.tsx, shared with the
            // Attention view's agents drawer (user 2026-09-30). A press goes
            // to the agent — a piled-away agent comes to the FRONT of its
            // pile first — through the canvas's one navigation, shared with
            // the registry that serves every other surface's menu.
            return <AgentTray map={map} rows={rows} query={trayQ} onQuery={setTrayQ}
              archived={trayArch} onArchived={setTrayArch} onPick={goToAgent}
              showQueuedModelBadge={false}
              compactAt={tree.compact_at} refs={canvasRefs}
              /* the row's menu is the agent's own (canvas/agentmenu.tsx),
                 opened from the ROW. NOT at compact, exactly where the card
                 itself has no menu either: there the card is a map marker
                 with no desk, no chips and no handlers (mapMode in cards.tsx),
                 so there would be nothing to be at parity with. */
              onRowMenu={(e, n, go) => {
                if (!compact) menu.open(e, () => trayRowMenu(n, go, ask, deskNow))
              }} />
          }} />
          </PinFrame>
        )}
        <button className="tray-toggle" title="every agent, by hierarchy"
          onClick={() => setTrayOpen((o) => !o)}>
          <ViewListIcon fontSize="inherit" /> agents
        </button>
      </div>
      </MaybePortal>
      {/* desks the last session left in windows of their own come back as those windows (DeskHosts restores
          them through MovableSurface `windowed`); the canvas keeps its own desk for each agent as well */}
      </div>{/* .canvas-world */}
      {/* THE OVERLAYS ARE OUTSIDE `.canvas-world` (2026-09-29). They used to
          sit inside it, so while the Attention view was presented every
          dialog the canvas owns — a watchdog's detail, an agent's inbox or
          docket, a document — opened INVISIBLE: `.canvas-world-hidden` hides
          every descendant (measured: the watchdog dialog's heading computed
          `visibility: hidden` under the Attention stage). The world wrapper is
          `display: contents`, so moving its end changes no layout at all; it
          only stops these dialogs being put away with the canvas. */}
      {/* Canvas-owned dialogs must escape the viewport's stacking context,
          including when a temporary desk opens them. MaybePortal is a no-op
          on desktop; use the same document-aware portal as desk confirmations.
          Keep it mounted so dialog drafts survive canvas/desk changes. */}
      <ModalOverPins>
      {configs.ids.map(configId => map.get(configId) && (
        /* §4.8: an archived seat arrives summarised and this panel needs its
           `scope`, so it waits for the detail fetch rather than throwing */
        <ConfigLayer key={`${slug}/${configId}`} over={configOver.has(configId)}><NodeDetailGate slug={slug} node={map.get(configId)!}>
          {(n) => (
        <NodeConfig node={n} map={map} tree={tree} slug={slug}
          op={op} toast={toast} claudeProvider={claudeProvider} codexProvider={codexProvider}
          antigravityProvider={antigravityProvider} openrouterProvider={openrouterProvider}
          langserverProvider={langserverProvider} museProvider={museProvider}
          presence={presence}
          onScratchFolder={scratchFolderAction(slug, n.id, toast, n.kind === 'project' ? 'team' : undefined)}
          onTeamScratchFolder={scratchFolderAction(slug, n.id, toast, 'team')}
          refs={canvasRefs} onFocusAgent={centerOn}
          target={configTarget?.id === n.id ? configTarget : null}
          close={() => {
            configs.close(configId); setConfigTarget((t) => t?.id === configId ? null : t)
            setConfigOver(old => old.has(configId) ? new Set([...old].filter(id => id !== configId)) : old)
          }} />)}
        </NodeDetailGate></ConfigLayer>
      ))}
      {/* no lineage panel: Orgtree 4 keeps no prior generations (ledger B1) */}
      {dogViews.ids.map(id => <WatchdogInstance key={`${slug}/${id}`} slug={slug} id={id} toast={toast}
        op={op} dogs={tree.watchdogs} close={() => dogViews.close(id)} />)}
      {docOpening && <MaybePortal><DocOpening key={`${slug}/${docOpening}`} slug={slug} docId={docOpening}
        close={() => setDocOpening(null)}
        onLoaded={(doc) => { setDocOpening(null); routeDocument(docOpening, doc.node, doc) }} /></MaybePortal>}
      {([['agent-gallery', agentReaders] as const, ['team-gallery', teamReaders] as const]).flatMap(([kind, list]) =>
        list.ids.map(id => {
          const own = instanceKind(kind, id), team = kind === 'team-gallery'
          const close = () => list.close(id)
          return <MaybePortal key={`${slug}/${own}`}><AgentGalleryModal key={`${slug}/${own}`} slug={slug} nid={id}
            node={map.get(id)} toast={toast} pinKind={own} team={team}
            presenterStateOf={(who) => map.get(who)?.state as 'live' | 'archived' | 'unrecoverable' | 'deleted' | undefined}
            onTeam={(next) => { if (next !== team) switchReaderScope(id, next) }}
              initialDocument={readerDoc[own]?.id} initialLoaded={readerDoc[own]?.loaded}
              onShown={document => noteReaderShown(own, document)}
            // a reference to anything but a document lives BEHIND the reader,
            // so a centred reader closes first
            refs={{ world: canvasRefs.world, onOpen: (r: ResolvedRef) => {
              if (r.ref.kind === 'doc') { openDocView(r.ref.id); return }
              closeIfCentred(own, close, slug); canvasRefs.onOpen(r)
            } }}
            onFocusAgent={(agent) => { closeIfCentred(own, close, slug); centerOn(agent) }}
            close={close} /></MaybePortal>
        }))}
      {inboxes.ids.map(inboxId => {
        const node = map.get(inboxId)
        if (!node) return null
        // this agent's own jump: another mailbox's request is not its own
        const jump = nodeInboxJump?.agent === inboxId ? nodeInboxJump : null
        const folder = nodeInboxFolder?.agent === inboxId ? nodeInboxFolder : null
        const close = () => { inboxes.close(inboxId); setNodeInboxJump((j) => j?.agent === inboxId ? null : j) }
        return node.kind === 'project'
          // a project's own mailbox, as its desk's inbox tab shows it
          ? <MaybePortal key={`${slug}/${inboxId}`}><ProjectInboxModal node={node} slug={slug} tree={tree} map={map} op={op}
            toast={toast} refs={canvasRefs}
            jumpTo={jump?.id ?? null} jumpSeq={jump?.seq} folder={folder}
            onFocusAgent={centerOn} close={close} /></MaybePortal>
          : <MaybePortal key={`${slug}/${inboxId}`}><NodeInboxModal node={node} slug={slug}
            toast={toast}
            tierOf={(id) => nodeTierOf(map.get(id))}
            hasAgent={(id) => map.has(id)}
            refs={canvasRefs}
            jumpTo={jump?.id ?? null} jumpSeq={jump?.seq}
            onFocusAgent={centerOn} close={close} /></MaybePortal>
      })}
      {dockets.ids.map(agentDocketId => map.has(agentDocketId) && (
        <MaybePortal key={`${slug}/${agentDocketId}`}><AgentDocketModal key={`${slug}/${agentDocketId}`} slug={slug}
          nid={agentDocketId} team={docketTeam[agentDocketId] ?? false}
          onTeamChange={(team) => setDocketTeam((t) => ({ ...t, [agentDocketId]: team }))}
          tree={tree} toast={toast} refs={canvasRefs}
          close={() => dockets.close(agentDocketId)} /></MaybePortal>
      ))}
      {slotsPanels.ids.map(projectSlotsId => (
        <MaybePortal key={`${slug}/${projectSlotsId}`}><ProjectSlotsModal key={`${slug}/${projectSlotsId}`} slug={slug} nid={projectSlotsId}
          tree={panelTree} map={map} op={op} toast={toast} onJump={goToAgent}
          close={() => slotsPanels.close(projectSlotsId)} /></MaybePortal>
      ))}
      {listenersPanels.ids.map(projectListenersId => (
        <MaybePortal key={`${slug}/${projectListenersId}`}><ProjectListenersModal key={`${slug}/${projectListenersId}`} slug={slug} nid={projectListenersId}
          tree={panelTree} map={map} op={op} toast={toast} onJump={goToAgent} refs={canvasRefs}
          close={() => listenersPanels.close(projectListenersId)} /></MaybePortal>
      ))}
      {teams.ids.map(teamId => map.has(teamId) && (
        <MaybePortal key={`${slug}/${teamId}`}><TeamModal key={`${slug}/${teamId}`} map={map} nid={teamId}
          refs={canvasRefs} onPick={goToAgent} compactAt={tree.compact_at}
          close={() => teams.close(teamId)} /></MaybePortal>
      ))}
      {pileOpen && piles.get(pileOpen) && (
        <MaybePortal><PilePicker org={slug} pile={piles.get(pileOpen)!} map={map} op={op} toast={toast}
          ready={piles.get(pileOpen)!.kind !== 'a' || !(map.get(piles.get(pileOpen)!.parent)?.hidden_retired_children ?? 0)}
          onPick={(nid) => { setFront(pileOpen, nid); setPileOpen(null) }}
          close={() => setPileOpen(null)} /></MaybePortal>
      )}
      {/* hide-retired: the token's list — the same picker the retired pile
          uses (ordering, turn stats, the op-gated delete-all row), fed a
          synthesized pile of the HIDDEN retirees under this parent. Picking
          one routes through centerOn, whose reveal hook shows the card and
          glides to it. */}
      {retiredOpen && retiredCounts.has(retiredOpen) && (
        <MaybePortal><PilePicker org={slug} map={map} op={op} toast={toast}
          ready={!(map.get(retiredOpen)?.hidden_retired_children ?? 0)}
          pile={{ key: retiredOpen + '|h', parent: retiredOpen, kind: 'a',
            list: (prunedView.retiredByParent.get(retiredOpen) ?? []).map((c) => c.id),
            total: retiredCounts.get(retiredOpen),
            front: prunedView.retiredByParent.get(retiredOpen)?.[0]?.id ?? '' }}
          onPick={(nid) => { setRetiredOpen(null); centerOn(nid) }}
          close={() => setRetiredOpen(null)} /></MaybePortal>
      )}
      {oiOpen && tree.org_inbox?.enabled !== false && (
        <MaybePortal><OrgInboxModal inbox={tree.org_inbox} net={tree.net} map={map} slug={slug} toast={toast}
          jumpTo={oiJump?.id ?? null} jumpSeq={oiJump?.seq} party={oiParty} thread={oiThread} threadsTabSeq={oiThreadsTab} newThreadBinder={oiNewBinder} feed={oiFeed} feedsTabSeq={oiFeedsTab}
          refs={canvasRefs}
          onFocusAgent={centerOn}
          close={() => {
            setOiOpen(false); setOiJump(null); setOiParty(null); setOiThread(null); setOiThreadsTab(0); setOiNewBinder(null); setOiFeed(null); setOiFeedsTab(0)
            // closing the panel acknowledges the whole log (same idiom as the
            // eye's glow: opening acknowledges attention)
            if (tree.org_inbox?.unread) orgInboxRead(slug).catch(() => {})
          }} /></MaybePortal>
      )}
      {/* ---- the desk SHEET (D-123, mobile only): full-screen, portaled,
          authored 1:1 — DeskChat's `bare` mode is exactly the unscaled desk
          body the sheet needs. Explicit state; the camera never moves. */}
      {sheetId && map.get(sheetId) && (() => {
        const n = map.get(sheetId)!
        const myDogs = (tree.watchdogs ?? []).filter((w) => w.owner === sheetId)
        const myDogTotal = tree.watchdog_counts?.[sheetId]?.total ?? myDogs.length
        const sheetLastTurn = n.turns?.[n.turns.length - 1]
        return (
          <MaybePortal>
            <div className="mobsheet">
              <header className="mobsheet-head">
                <TierChip tier={nodeTierOf(n)} agentName={n.id} />
                <b className="ms-name" data-copy-agent-name={n.id}>{n.id}</b>
                <TrayStatus node={n} turn={sheetLastTurn} live={n.state === 'live'} />
                <span className="spacer" />
                {myDogs.length > 0 &&
                  <button className="ms-btn" onClick={() => setSheetDogs((v) => !v)}>
                    ◉ {myDogTotal}</button>}
                {n.state === 'live' &&
                  <button className="ms-btn" title="hire a report"
                    onClick={() => setHireOpen(true)}>＋</button>}
                <button className="ms-btn" title="mail"
                  onClick={() => openInbox(sheetId)}>✉</button>
                <button className="ms-btn" title="permissions & settings"
                  onClick={() => toggleConfig(sheetId)}>⚙</button>
                <button className="ms-btn ms-close" onClick={() => setSheetId(null)}>✕</button>
              </header>
              {sheetDogs && myDogs.length > 0 && (
                <div className="ms-doglist">
                  {myDogTotal > WATCHDOG_CARD_LIMIT ? <WatchdogGroup owner={sheetId} dogs={myDogs} total={myDogTotal} org={slug}
                    onOpen={(id,dog)=>{routeDog(id,false,dog);setSheetDogs(false)}}/> : myDogs.map((w) => (
                    <WatchdogLink key={w.id} dog={w} org={slug} countdown
                      onOpen={() => { routeDog(w.id, false, w); setSheetDogs(false) }}>
                      {w.name} · {w.once ? 'one-shot dog · ' : ''}
                      {w.spent ? 'departing' : w.state}
                    </WatchdogLink>
                  ))}
                </div>
              )}
              <div className="mobsheet-body">
                <DeskChat bare node={n} map={map} op={op} slug={slug}
                  toast={toast} compactAt={tree.compact_at}
                  maxTop={tree.max_top_grant ?? 1000} pxc={pxPerCredit}
                  onMailLink={openMail} onWorkLink={openWork} onOpenDoc={openDocView}
                  onLineage={() => toggleLineage(sheetId)}
                  onConfig={() => toggleConfig(sheetId)}
                  onJump={(id) => {
                    if (id !== USER && mapRef.current.has(id)) setSheetId(id)
                  }}
                  onDismiss={hideRetired && n.state === 'archived' && shownRetired.has(sheetId)
                    ? () => dismissRetiredAgent(sheetId) : undefined} />
              </div>
            </div>
          </MaybePortal>
        )
      })()}
      {hireOpen && sheetId && map.get(sheetId) && (
        <MaybePortal>
          <HireSheet anchor={map.get(sheetId)!} seats={seats} codexHire={codexHire}
            antigravityHire={antigravityHire} claudeHire={claudeHire}
            openrouterHire={openrouterHire} langserverHire={langserverHire} museHire={museHire}
            checking={!!providerPayload?.checking}
            defaultGrant={draftOpeningGrant({parent: sheetId}, tree.default_top_grant, map)}
            sideDefaultGrant={draftOpeningGrant({parent: map.get(sheetId)!.parent ?? null}, tree.default_top_grant, map)}
            onClose={() => setHireOpen(false)}
            onSettings={onAccounts ? () => {
              setHireOpen(false); onAccounts()
            } : undefined}
            onHire={(tier, name, grant, placement) => {
              const a = map.get(sheetId)!
              const parentOf = !a.parent || a.parent === USER ? null : a.parent
              const parent = placement === 'below' ? a.id : parentOf
              // judged on the ring as it is NOW, before the hire changes it
              const pin = placement === 'left' || placement === 'right' ? ringSide(a, placement) : null
              // only a metered key can run the model: the sheet has no Account row, so the
              // hire opens as a draft, whose settings ask for the account
              if (hireNeedsChoice(slug, tier, tree.default_account)) {
                setHireOpen(false)
                spawn(placement === 'below' ? a.id : parentOf ?? USER, tier)
                toast([chooseAccountText(tier)])
                return
              }
              const museAccount = hireAccount(slug, tier, tree.default_account)
              const body: Parameters<OpFn>[0] = { op: 'hire', parent, tier, grant, name,
                ...newHirePlacement(placement !== 'below'),
                ...(placement === 'above' ? { above: a.id } : {}),
                ...(museAccount ? { account: museAccount } : {}) }
              const steps: Record<string, unknown>[] = [{ ...body, ...(placement === 'above' ? { hire_type: 'superior', target: a.id } : {}) }]
              if (pin) steps.push({ op: 'reorder', node: '$0.node', ...(pin === 'left' ? { before: a.id } : { after: a.id }) })
              const hired = tree.undo_history ? userGesture(slug, steps, `Hire ${tierLabel(tier)}`)
                .then((r): OpResult => ({ ...(r.results?.[0] ?? {}), history_entry: r.history_entry })) : op(body)
              hired
                .then((r) => {
                  const born = r?.node
                  if (typeof born === 'string' && born)
                    rememberHire(slug, { tier, superior: parent })
                  if (typeof born === 'string' && born) {
                    // The superior splice belongs to the hire transaction.
                    // Side placement alone has a cosmetic ordering follow-up.
                    if (pin && !tree.undo_history) {
                      void reorderNode(slug, born, pin === 'left'
                        ? { before: a.id } : { after: a.id }).catch(() => {})
                    }
                    toast([`hired ${born}`, ...(r.history_entry ? formatOpWarnings(r) : [])], historyUndo(slug, r))
                  }
                  setHireOpen(false)
                })
                .catch((e: Error) => toast([`hire failed: ${e.message}`]))
            }} />
        </MaybePortal>
      )}
      </ModalOverPins>
    </div>
    {/* THE TEMPORARY DESK — inside `DeskHosts`, because its `borrow` slot has
        to register in the ONE desk registry; that is what lets it take the
        canonical desk and have the registry give it back. Outside the viewport
        for the same reason as the org slot: it must not inherit the pan/zoom
        transform, and it must survive the canvas being hidden. */}
    {projectDesks.ids.map(projectDeskId => map.get(projectDeskId)?.kind === 'project' && (
      <ProjectDeskModal key={`${slug}/${projectDeskId}`} node={map.get(projectDeskId)!} slug={slug} tree={tree} map={map} op={op} toast={toast}
        focusRequest={projectDeskFocus[projectDeskId] ?? 0}
        refs={canvasRefs} close={() => projectDesks.close(projectDeskId)}
        // its pin makes the agent pin layer's window, as TempDeskModal's below
        pinAsWindow={!isMobile && !pinnedIds.has(projectDeskId)
          ? (client) => {
            const box = canvasBox(viewportRef.current?.ownerDocument ?? document, slug)
            const rect = { ...client, x: client.x - (box?.x ?? 0), y: client.y - (box?.y ?? 0) }
            const result = addPin(slug, projectDeskId, rect, { client, viewport: box ? {w: box.w, h: box.h} : null })
            if (result.ok) projectDesks.close(projectDeskId)
            else toast([result.reason])
          } : undefined}
        onJump={(id) => { projectDesks.close(projectDeskId); centerOn(id) }}
        onConfig={() => toggleConfig(projectDeskId)} onOpenDoc={openDocView} />
    ))}
    {tempDeskId && map.get(tempDeskId) && (
      <TempDeskModal node={map.get(tempDeskId)!} close={() => setTempDeskId(null)}
        // Measure the modal before ending its borrow. Pins store canvas-local
        // coordinates, while the modal's measured rectangle is window-local.
        // No button for an agent already pinned (the glance is then borrowing
        // that very pin) or where there is no pinning at all (mobile).
        onPin={!isMobile && !pinnedIds.has(tempDeskId)
          ? (client) => {
            const box = canvasBox(viewportRef.current?.ownerDocument ?? document, slug)
            const rect = { ...client, x: client.x - (box?.x ?? 0), y: client.y - (box?.y ?? 0) }
            const result = addPin(slug, tempDeskId, rect, { client, viewport: box ? {w: box.w, h: box.h} : null })
            if (result.ok) setTempDeskId(null)
            else toast([result.reason])
          } : undefined}
        desk={{
          map, op, slug, toast,
          compactAt: tree.compact_at,
          maxTop: tree.max_top_grant ?? 1000,
          pxc: pxPerCredit,
          onMailLink: openMail, onWorkLink: openWork, onOpenDoc: openDocView,
          // Opening a glance leaves the camera alone. An explicit jump uses
          // the normal desk navigation and dismisses the glance so the target
          // is visible, including hidden retired reports revealed by centerOn.
          onJump: (id) => { setTempDeskId(null); centerOn(id) },
          onLineage: () => toggleLineage(tempDeskId),
          onConfig: () => toggleConfig(tempDeskId),
        }} attention={attentionPanel} />
    )}
    {/* THE ORG SLOT — a sibling of the viewport, inside this host's providers.
        Outside the viewport so it escapes the pan/zoom transform and so its
        own stage can be hidden without touching the pin layer; inside
        `DeskHosts` so a desk it mounts registers in the ONE registry and
        cannot become a second live composer. It is focusable (tabIndex -1)
        because the world hands it focus when the canvas goes away. */}
    {/* attention desks in windows of their own (attention/deskwindows.tsx, 4.6.1): the Attention view's agent desk
        with the same routes the org slot gives it */}
    {attentionPanel && <AttentionDeskWindows {...attentionPanel} />}
    {renderOrgSlot && <div className="org-slot" ref={slotRef} tabIndex={-1}
      style={slotBox ? { left: slotBox.x, top: slotBox.y, width: slotBox.w, height: slotBox.h } : undefined}>
      {renderOrgSlot({
        slug, tree, op, toast, map, posOf,
        attentionDraft: worldHidden && draft && !draft.project ? {
          pos: { x: 0, y: 0 }, draft, map, seats,
          maxTop: tree.max_top_grant ?? 1000,
          defaultTop: tree.default_top_grant ?? 50, tree, zoom: 1.8,
          pxc: pxPerCredit, onConfirm: confirmDraft, onCancel: cancelDraft, pending: !!pendingHire,
          onTierChange: tier => setDraft(current => current ? { ...current, tier } : null),
          hires: { claudeHire, codexHire, antigravityHire, openrouterHire, langserverHire, museHire },
          onGrant: setDraftGrant,
          form: draftForm ?? undefined,
          onFormChange: update => setDraftForm(current => current ? update(current) : current),
        } : null,
        onOpenItem: onWorkItem,
        onFocusAgent: centerOn,
        onOpenDoc: openDocView,
        onOpenMail: openMail,
        // the same routes the canvas's own desks get — no stubs, and nothing
        // the slot has to invent
        deskExtras: {
          compactAt: tree.compact_at,
          maxTop: tree.max_top_grant ?? 1000,
          pxc: pxPerCredit,
          onMailLink: openMail,
          onWorkLink: openWork,
          onOpenDoc: openDocView,
          onJump: centerOn,
        },
        projectDesk: projectDeskOf,
      })}
    </div>}
    </DeskHosts>
    </DeskDogsProvider>
    </TeamListNavigation.Provider>
    </TeamListOrder.Provider>
    </AgentSurfaceRoutesProvider>
    </OrgDefaultEffort.Provider>
    </ForegroundViewContext.Provider>
    </OrgKillswitchContext.Provider>
    </ObjectNavProvider></AgentNavProvider>
  )
}

/** compact hire form (D-125 ③): the four edge-gated chip sets depend on
 *  cursor-proximity tracking with no touch equivalent, so at compact hiring
 *  is a full-screen form — and it carries PLACEMENT, so the F-03 side-hire
 *  and FR-25 splice semantics survive: below (report), left/right (coworker
 *  ordering), above (new superior — the anchor moves under the hire). */
// exported for the rendered-surface tests, the same way `NodeConfig`,
// `LineagePanel` and `UsageModal` are: a hire is CHOSEN here, so the
// capability note this sheet draws needs a control that mounts the real
// component rather than a helper standing in for it.
export function HireSheet({ anchor, seats, codexHire, antigravityHire, claudeHire, openrouterHire, langserverHire,
  museHire: museHireProp, checking, defaultGrant, sideDefaultGrant = defaultGrant,
  onHire, onSettings,
  onClose }: {
  anchor: CanvasNode
  seats: Record<string, number>
  codexHire?: HireState | null
  antigravityHire?: HireState | null
  claudeHire?: HireState | null
  openrouterHire?: HireState | null
  langserverHire?: HireState | null
  /** the Muse family (default: the payload the canvas adopted) */
  museHire?: HireState | null
  /** the engine is still checking the sign-ins: say so, never "not set up" */
  checking?: boolean
  defaultGrant: number
  sideDefaultGrant?: number
  onHire: (tier: string, name: string, grant: number,
    placement: 'below' | 'left' | 'right' | 'above') => void
  onSettings?: () => void
  onClose: () => void
}) {
  // re-render on the "show legacy models" flip — `codexTierOffer` reads it
  useShowLegacyModels()
  // opening the sheet re-reads agy's model list (Argon, Krypton, Neon, Carbon)
  useAgyModelsRefresh()
  const museHireAdopted = useMuseHire()
  const museHire = museHireProp ?? museHireAdopted
  // D-199: which families this sheet may show, by the one shared rule.
  const famRows = useMemo(() => ([
    { key: 'claude', label: 'model tier — Claude', tiers: TIERS,
      letters: TIER_LETTER, hire: claudeHire,
      seatOf: (t: string) => seats[t] ?? TIER_SEAT[t] ?? 0 },
    { key: 'codex', label: 'Codex', tiers: CODEX_TIERS,
      letters: CODEX_TIER_LETTER, hire: codexHire,
      seatOf: (t: string) => seats[t] ?? CODEX_TIER_SEAT[t] ?? 0 },
    { key: 'antigravity', label: 'Antigravity', tiers: ANTIGRAVITY_TIERS,
      letters: ANTIGRAVITY_TIER_LETTER, hire: antigravityHire,
      seatOf: (t: string) => seats[t] ?? ANTIGRAVITY_TIER_SEAT[t] ?? 0 },
    // the Muse family: each tier only while the account's own catalog lists it
    { key: 'muse', label: 'Muse', tiers: MUSE_TIERS,
      letters: MUSE_TIER_LETTER, hire: museHire,
      seatOf: (t: string) => seats[t] ?? MUSE_TIER_SEAT[t] ?? 0 },
    // the OpenRouter family: the favorites, from the registry the payload
    // fills (their letters already live in TIER_LETTER)
    { key: 'openrouter', label: 'OpenRouter', tiers: openrouterTierIds(),
      letters: TIER_LETTER, hire: openrouterHire,
      seatOf: (t: string) => seats[t] ?? anyTierSeat(t) },
    // the Language model server family: models offered on the user's own servers
    { key: 'langserver', label: 'Language model servers', tiers: langserverTierIds(),
      letters: TIER_LETTER, hire: langserverHire,
      seatOf: (t: string) => seats[t] ?? anyTierSeat(t) },
  ] as const)
    // `listed` is what the sheet shows (the dearest seat first, the one
    // listing rule); `tiers` stays the order the default below is taken from
    .map((f) => ({ ...f, offer: familyOffer(f.hire),
                   listed: (f.key === 'openrouter' || f.key === 'langserver'
                     ? f.tiers
                     : f.key === 'antigravity'
                       ? orderAntigravityTiers(f.tiers, f.seatOf, 'desc')
                       : bySeatDesc(f.tiers, f.seatOf)) as readonly string[],
                   reason: hireDisabledReason(f.hire, f.key === 'claude' ? 'Claude' : f.label) }))
    // an OpenRouter row with no favorites yet has no buttons to draw
    .filter((f) => f.offer !== 'hide' && f.tiers.length > 0),
  // the registry is not React state: its ids ride the deps so a favorite
  // added while this sheet is open reaches the rows on the next payload
  [claudeHire, codexHire, antigravityHire, openrouterHire, langserverHire, museHire, seats,   // eslint-disable-line react-hooks/exhaustive-deps
   openrouterTierIds().join(','), langserverTierIds().join(',')])
  // ⚠ THE DEFAULT TIER IS THE FIRST OFFERABLE ONE, NOT A CONSTANT. It was the
  // literal 'sonnet', so on a machine with only Codex set up this sheet opened
  // pre-selected on a model that could not run — the same bug as the buttons,
  // one field over: the form's own initial value asserted an availability
  // nobody had checked. Falls back to '' when nothing is offerable, which the
  // submit guard below already treats as not-ready.
  // a codex row can carry tiers that are individually hidden (a legacy
  // token, an unconfirmed rollout tier — `tierOffer`), so the default can't
  // just be "the family's first tier" — it has to be the first tier that is
  // ITSELF offerable.
  const tierOffer = (f: (typeof famRows)[number], t: string): FamilyOffer =>
    hireTierOffer(f.key, f.hire, t)
  // re-render when tier limit warnings change
  useHireTierLimitWarnings()
  const tierReason = (f: (typeof famRows)[number], t: string): string =>
    hireTierDisabledReason(t, f.hire, f.key === 'claude' ? 'Claude' : f.label)
  const offerableTiers = famRows.flatMap((f) => f.tiers.filter((t) => tierOffer(f, t) === 'offer'))
  const firstOfferable = offerableTiers.find((t) => !hireTierLimitWarning(t)) ?? offerableTiers[0] ?? ''
  const providersOff = [claudeHire, codexHire, antigravityHire, openrouterHire, langserverHire, museHire]
    .some((h) => h?.userEnabled === false)
  const [tier, setTier] = useState(firstOfferable)
  // the payload arrives after mount, so the first offerable tier can appear a
  // beat later; adopt it only while the user has not chosen for themselves
  const touched = useRef(false)
  useEffect(() => {
    if (!touched.current && firstOfferable && tier !== firstOfferable)
      setTier(firstOfferable)
  }, [firstOfferable])   // eslint-disable-line react-hooks/exhaustive-deps
  const pickTier = (t: string) => { touched.current = true; setTier(t) }
  const [name, setName] = useState('')
  const [grant, setGrant] = useState(defaultGrant)
  const grantTouched = useRef(false)
  const [placement, setPlacement] =
    useState<'below' | 'left' | 'right' | 'above'>('below')
  const normalizedName = normalizeUserEnteredName(name.toLowerCase())
  const ok = /^[a-z][a-z0-9-]{1,29}$/.test(normalizedName) && !!tier
  return (
    <ModalOverPins><div className="overlay" onPointerDown={(e) => e.stopPropagation()}>
      <div className="settings hire-sheet">
        <h3>Hire{placement === 'below' ? ` under ${anchor.id}`
          : placement === 'above' ? ` above ${anchor.id}`
          : ` beside ${anchor.id}`}</h3>
        {/* each provider's tiers on their own row (user spec 2026-08-28) —
            the compact form's version of the canvas's mirrored rows.
            D-199: the SAME offer rule as the canvas chips, from the same
            `familyOffer` — a row whose CLI is not installed is not rendered
            at all, a row that is installed-but-signed-out renders disabled
            with its reason. This sheet used to show all three unconditionally
            and Claude always enabled. */}
        {famRows.map((f) => (
          <Fragment key={f.key}>
            <div className="field-label">
              {f.offer === 'offer' ? f.label : `${f.label} — ${f.reason}`}</div>
            <div className="hs-tiers">
              {f.listed.map((t) => {
                const tOffer = tierOffer(f, t)
                // 'hide' is a tier that leaves the sheet entirely, not one
                // rendered disabled — user ruling 2026-09-02 about the
                // gpt-reserve token (now a legacy token no surface offers),
                // applied here from the same `codexTierOffer` the canvas
                // chips read.
                if (tOffer === 'hide') return null
                const tWarn = tOffer === 'offer' ? hireTierLimitWarning(t) : null
                return (
                  <button key={t}
                    className={'hs-tier t-' + t + (tier === t ? ' on' : '') + (tOffer === 'disable' ? ' codex-preview' : '') + (tWarn ? ' limit-warn' : '')}
                    disabled={tOffer !== 'offer'}
                    title={modelChoiceTitle(t, tOffer === 'offer' ? tWarn : tierReason(f, t))}
                    onClick={() => pickTier(t)}>
                    <span className={'tier letter-chip t-' + t}>{f.letters[t]}</span>
                    {modelChoiceLabel(t, f.seatOf(t), tOffer === 'offer' ? undefined : tierReason(f, t))}
                  </button>
                )
              })}
            </div>
          </Fragment>
        ))}
        {tier && hireTierLimitWarning(tier) && (
          <div className="hire-limit-warn" role="note">⚠ {hireTierLimitWarning(tier)}</div>
        )}
        {checking && <div className="field-label hs-none-row" role="status">
          checking the sign-ins on this computer…</div>}
        {!famRows.length && !checking && (
          providersOff && onSettings
            ? <button className="hs-none hs-none-row" onClick={onSettings}>
              providers are off · App settings → Providers
            </button>
            : <div className="field-label hs-none-row">
              {providersOff
                ? 'providers are off · App settings → Providers'
                : 'no agent harness is set up on this machine'}
            </div>
        )}
        <div className="field-label">placement</div>
        <div className="hs-place">
          {([['below', 'report — under ' + anchor.id],
             ['left', 'coworker — before it'],
             ['right', 'coworker — after it'],
             ['above', 'superior — ' + anchor.id + ' moves under the hire']] as const)
            .map(([p, lbl]) => (
              <button key={p} className={'ask-row' + (placement === p ? ' on' : '')}
                onClick={() => { setPlacement(p); if (!grantTouched.current) setGrant(p === 'below' ? defaultGrant : sideDefaultGrant) }}>
                <span className={'ask-dot' + (placement === p ? ' on' : '')} />
                <span className="ask-row-body">{lbl}</span>
              </button>
            ))}
        </div>
        <div className="field-label">name</div>
        <input value={name} placeholder="lowercase-slug"
          onChange={(e) => setName(e.target.value.toLowerCase())} />
        <div className="field-label">credit grant</div>
        <input type="number" min={0} value={grant}
          onChange={(e) => { grantTouched.current = true; setGrant(Math.max(0, Math.round(Number(e.target.value) || 0))) }} />
        <div className="row">
          <button className="primary" disabled={!ok}
            onClick={() => onHire(tier, normalizeUserEnteredName(name), grant, placement)}>hire</button>
          <button onClick={onClose}>cancel</button>
        </div>
      </div>
    </div></ModalOverPins>
  )
}

/** "Chat from your phone" in the org window: once the first-use guide is
 *  done (or the org is older than the guide); the engine decides the rest of
 *  the bar (a live top-level agent, a first message, no link, the hub up). */
function PhoneCardAfterGuide({ slug, hidden }: { slug: string; hidden: boolean }) {
  const progress = useFirstUse(slug)
  if (hidden || (progress && progress.step !== 'done')) return null
  return <PhoneCard org={slug} where="org" />
}

/** Where an agent's settings window is drawn: in place, or over the surface
 *  that asked for it (`ModalOverPins`, the band a dialog raised from a panel
 *  uses), so that surface is still there under it when it closes. */
function ConfigLayer({ over, children }: { over: boolean; children: ReactNode }) {
  return over ? <ModalOverPins>{children}</ModalOverPins> : <MaybePortal>{children}</MaybePortal>
}
