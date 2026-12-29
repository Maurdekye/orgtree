import { CardFace } from './cardface'
import { RetiredBadge } from './retiredbadge'
import { FoldStack } from './foldbadge'
import type { FoldInfo } from './subtreefold'
import { grantLimits, hireGrantMax } from './creditgrant'
import { QueuedAccountBadge, QueuedModelBadge, QueuedFastBadge, SessionZeroBadge, SignInWaitBadge, HarnessWaitBadge } from './nextturn'
import { DndBadge } from './dnd'
import { hireTierDisabledReason, hireTierLimitWarning, hireTierOffer, modelTierOffer, seatCostLabel, signedOutHire } from './shared'
import { useClassicMailbox, userMailboxTitle } from '../mailboxpref'
import { chooseAccountText, draftAccountLimitWarning, hireAwaitsAccount } from './hireaccount'
import { CreditBarPaint, CreditBarStats, creditBarBackground } from './creditbarpaint'
import { creditSegments } from './creditsegments'
import { toggleAgentHalt } from './haltcontrol'
// canvas/cards.tsx — the canvas's card components: the overseer eye
// (UserNode) with its switchboard (EyeDesk), the hire chips (SpawnChips),
// the drag-adjustable CreditBar, the draft/hiring card (DraftNode), and the
// agent card itself (NodeSquare). Extracted verbatim from Canvas.tsx in the
// phase-3 split.

import { askHidden, useSubmittedAsks } from '../asksubmitted'
import { hasUnseenUserMention, useSeenMentions } from './agentmentions'
import { memo, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import type { MouseEvent, ReactNode } from 'react'
import { createPortal, flushSync } from 'react-dom'
import type { ToastFn, TreePayload } from '../types'
import { readQuickChat } from '../quickchat'
import { audienceAction, dissolveAll, getCharters, refreshAgyModels, unstickNode } from '../api'
// §4.8 — a card is drawn straight from its tree entry and cannot await a
// fetch, so anything it decides about an ARCHIVED seat reads the summary
// marker when the full field is not there. Never dereference `lineage` or
// `scope` here directly.
import { readOnlyAgent } from '../archived'
import { accountTint } from '../accounttint'
import { THEMES } from '../themes'
import {
  AutorenewIcon, BoltIcon, CheckIcon, CloseIcon, DocketIcon, FocusIcon, FullscreenIcon, FrozenIcon, LayersIcon,
  LockIcon, MailIcon, PinIcon, RetireIcon, SettingsIcon, StopIcon, WarnIcon, DocIcon, FolderIcon, TeamIcon,
} from '../icons'
import {
  effectiveReports, isTopLevel, anyTierSeat, draftOpeningGrant,MUSE_TIER_LETTER, MUSE_TIER_SEAT, MUSE_TIERS, useMuseHire, CODEX_TIER_LETTER, CODEX_TIER_SEAT, CODEX_TIERS, DESK_SCALE, deskDpi, DRAFT, familyOffer, fmtCredits, formatCount, freezeKind, FREEZE_LABEL_SHORT, ANTIGRAVITY_TIER_LETTER, ANTIGRAVITY_TIER_SEAT, ANTIGRAVITY_TIERS, isOpenRouterTier, langserverTierIds, legacyMark, NODE_H, optInLegacyHidden, NODE_W, openrouterTierIds, orderAntigravityTiers, procHaloClass, providerOf, stateLabel, TIER_LETTER, TIER_SEAT, tierLabel, TIERS, unicodeLength, USER, useShowLegacyModels,
  USER_H, USER_W, useAgentShortcuts, Z_MAX, Z_MINI,
} from './shared'
import type {
  AttentionPip, CanvasNode, DraftScope, DraftState, HireProviders, HireState, MailLinkFn, OpFn, Pile,
  WorkLinkFn,
  Pt,
} from './shared'
import {
  AgentWorkstate, ContextWheel, deriveAgentVisualState, deriveTurnState, isUsageFrozen, DeskChat, DestinationBusy, ErrorDot, LastTurnAge,
  MapModeIndicator, MapTurnAge, RouteBadge, ServingAccountBadge,
} from './desk'
import { EffortLevelBadge, QueuedEffortBadge } from './effort'
import { liveTeamCount } from './team'
import { useFastMode } from './fastmode'
import { agentNavProps, agentTooltipProps } from './agentnav'
import { DocChips } from './docs'
import { useContextMenu } from './contextmenu'
import type { MenuEntry } from './contextmenu'
import { AgentBatchHaltConfirm, AgentRetireConfirm, agentMenuEntries, continueFrozenOnAccount } from './agentmenu'
import { hireTierChoices, isLangServerTier, museEffortLevels } from './shared'
import { scratchFolderAction } from '../scratch-folder'
import { PickerPopover } from './pickerpopover'
import type { RetireKind } from './agentmenu'
import { openPortable } from '../portable'
import { BulkCompactConfirm, allAgents } from './bulkcompact'
import { cardIsDeskLayout, useDeskActionsNow } from './deskhosts'
import { isMobile } from '../mobile'
import { AgentName, TierChip } from './identity'
import { CardName } from './cardname'
import { FarZoomName, useFarZoomReveal } from './farzoomname'
import { ConfirmModal, DraftScopeModal } from './modals'
import { firstUseName, useFirstUse } from './firstuse'
import { peekStaffingOptions, tierEffortLevels, ownEffort, seatEffortLevels, seatHarness, useHireTierLimitWarnings } from './staffingoptions'
import { EFFORT_LEVELS } from './effortlevels'
import { normalizeUserEnteredName } from './nameinput'
import type { SlotLease } from './slots'
import { AgentSlotChips } from './slotchips'
import { MailboxIcon } from '../dm/mailboxicon'
import { chatTargetFor } from '../mailboxpref'
import { handleTouchBridgePointerDown, isSyntheticZeroClick, redirectTouchToCard, touchCardForHireStrip } from './touchhit'

// ------------------------------------------------------------- the overseer
interface UserNodeProps {
  onAgents?: (keepOpen?: boolean) => void
  retiredCount?: number
  onRetired?: () => void
  /** Org template defaults; manual Quick chat picks are read at menu-open time. */
  quickChatDefaults?: TreePayload['quick_chat']
  pos: Pt
  isDrop: boolean
  stats: { circ: number; seats: number; free: number }
  /** the inbox badge, already decided (D-169) — see `attentionPip` in
   *  canvas/shared.ts. Passed in rather than re-derived: several surfaces
   *  show it, and they used to each write the two-tier rule out by hand and
   *  drift apart on the tooltip. */
  pip: AttentionPip | null
  seats: Record<string, number>
  codexHire?: HireState | null
  antigravityHire?: HireState | null
  claudeHire?: HireState | null
  openrouterHire?: HireState | null
  langserverHire?: HireState | null
  museHire?: HireState | null
  /** D-199: route out of the no-harness state (opens the accounts panel). */
  onNoHarness?: () => void
  pxc: number
  zoom: number
  /** open the user's inbox. Reachable two ways (user 2026-09-11): the ✉ on
   *  the card, which appears only with agent-card shortcuts turned on, and
   *  the card's context menu, which does not depend on that setting. */
  onInbox?: (keepOpen?: boolean) => void
  /** Org-wide surfaces owned by the shell, not an arbitrary agent's views. */
  onDocket?: (keepOpen?: boolean) => void
  onPresentations?: (keepOpen?: boolean) => void
  /** open GENERAL org settings — the whole modal, not one of its tabs (user
   *  ruling 2026-09-11). When absent, the ⚙ and the menu entry both
   *  disappear rather than becoming dead controls. */
  onGear?: (keepOpen?: boolean) => void
  onSpawn: (tier: string) => void
  onMailLink: MailLinkFn
  onWorkLink: WorkLinkFn
  focused: boolean
  /** the switchboard panels' `eligible`, as an agent card's desk: false while
   *  the canvas is behind the presented Attention view (DeskChatProps.eligible) */
  deskEligible?: boolean
  eyeW: number
  onFocus?: () => void
  posX: (id: string) => number
  onJump?: (id: string) => void
  map: Map<string, CanvasNode>
  op: OpFn
  slug: string
  toast: ToastFn
  compactAt?: number
  maxTop?: number
  /** FR-03: open a presented document in the in-page reader */
  onOpenDoc?: (id: string) => void
  /** per-node lineage/config for the switchboard panel headers (they mirror
   *  the desk header identically — user spec 2026-08-19) */
  onNodeLineage?: (id: string) => void
  onNodeConfig?: (id: string) => void
  /** pinned agents keep their tab but not a second chat — see EyeDeskProps */
  pinnedIds?: ReadonlySet<string>
  onShowPin?: (id: string) => void
  /** create a project node at the top level (docs/rust-engine/PROJECT-NODES.md) */
  onNewProject?: () => void
  /** import an export file at the top level of the org (canvas/portable.tsx). USER 2026-12-08
   *  m750caa965746 moved it here from the empty-canvas menu */
  onImport?: () => void
}

export function UserNode({ pos, isDrop, stats, pip, seats, codexHire, claudeHire, onNoHarness,
  antigravityHire, openrouterHire, langserverHire, museHire,
  pxc, zoom, onInbox, onDocket, onPresentations, onGear, onSpawn, onAgents,
  onMailLink, onWorkLink,
  focused, deskEligible = true, eyeW, onFocus, posX, onJump, map, op, slug, toast, quickChatDefaults,
  compactAt, maxTop, onOpenDoc, onNodeLineage, onNodeConfig,
  pinnedIds, onShowPin, onNewProject, onImport, retiredCount = 0, onRetired }: UserNodeProps) {
  // the eye's hire chips collapse behind the same far-zoom ⋯ toggle as every
  // other node's (NodeSquare's expandedHireEdge) — the eye has one static
  // edge (soleHire), so a plain boolean stands in for that per-edge map.
  // Cleared on zoom change so a cluster can't be left floating after the
  // camera moves, same as NodeSquare.
  const [expandedHire, setExpandedHire] = useState(false)
  const expandedHireRef = useRef(false); expandedHireRef.current = expandedHire
  const guideHire = useFirstUse(slug)?.step === 'token'
  useEffect(() => { if (expandedHireRef.current) setExpandedHire(false) }, [zoom])
  // The ✉ and ⚙ came BACK on 2026-09-11, but conditionally: the user asked
  // for them "only when Show agent card shortcuts is enabled", and that
  // setting's default stays OFF. It is the SAME flag that governs every
  // agent card's hover row (`.sq-actions` in NodeSquare below) — one setting
  // for "show me the shortcut buttons", not a second one that could be set
  // differently and leave the reader wondering which card obeys which.
  const showShortcuts = useAgentShortcuts()
  const classicView = useClassicMailbox()
  const menu = useContextMenu()
  const [askingRetireAll, setAskingRetireAll] = useState(false)
  const [askingCompactAll, setAskingCompactAll] = useState(false)
  const [askingHaltAll, setAskingHaltAll] = useState<boolean | null>(null)
  // ⚠ THE MENU IS THE UNCONDITIONAL ROUTE. The two buttons above are a
  // convenience that most readers will never switch on, so every action they
  // offer has to be reachable without them — otherwise turning the setting
  // off would silently remove capabilities rather than just tidying the card.
  // Retire-all is here and nowhere else on the canvas; its other door is the
  // Hire defaults tab in org settings.
  const menuEntries = (): MenuEntry[] => {
    // USER 2026-10-19: group Open actions in the shared submenu, replacing
    // the 2026-10-11 flat layout. Other actions keep their top-level order.
    // the menu just opened on a model choice: re-read agy's model list
    refreshAgyModels()
    const choices = hireTierChoices({ claudeHire, codexHire, antigravityHire, openrouterHire, langserverHire, museHire })
    const remembered = readQuickChat(slug, quickChatDefaults).tier
    const quickTier = choices.find(c => c.tier === remembered && c.offer === 'offer')?.tier
    const entries: MenuEntry[] = [
      { label: 'Focus', onSelect: () => onFocus?.(), disabled: !onFocus },
      { label: 'Hire an agent',
        title: 'Click to open the hire form for the current Quick chat model; hover or press Right to choose a tier. '
          + 'If no Quick chat model is set or it is unavailable here, click opens the tier submenu.',
        submenuOnly: !quickTier, disabled: choices.length === 0,
        onSelect: () => { if (quickTier) onSpawn(quickTier) },
        children: choices.map(({ tier, offer, reason, warning }) => ({
          label: tierLabel(tier), disabled: offer !== 'offer',
          warning: offer === 'offer' && Boolean(warning),
          title: offer === 'offer'
            ? (warning ? `Open a ${tierLabel(tier)} hire at the top level — ${warning}` : `Open a ${tierLabel(tier)} hire at the top level`)
            : reason,
          onSelect: () => onSpawn(tier),
        })),
      },
    ]
    if (onNewProject) {
      entries.push({ label: 'New project…', title: 'a project node at the top level: its agents work on it',
        onSelect: () => onNewProject() })
    }
    if (onImport) {
      entries.push({ label: 'Import…', title: 'Create the agents of an export file at the top level of this organization',
        onSelect: () => onImport() })
    }
    if (onRetired && retiredCount > 0) {
      entries.push({ label: `Open retired list (${retiredCount})`, onSelect: onRetired })
    }
    const openEntries: MenuEntry[] = []
    if (onInbox) openEntries.push({ label: 'Inbox', onSelect: () => onInbox(true) })
    if (onDocket) openEntries.push({ label: 'Global docket', onSelect: () => onDocket(true) })
    if (onPresentations) openEntries.push({ label: 'Presentations', onSelect: () => onPresentations(true) })
    const sharedScratch = scratchFolderAction(slug, '', toast, 'shared')
    if (sharedScratch) openEntries.push({ label: 'Shared scratch folder', onSelect: sharedScratch })
    if (openEntries.length) entries.push({ label: 'Open', onSelect: () => onFocus?.(), actionDisabled: !onFocus,
      title: 'Click to focus the switchboard; hover or press Right to choose what to open', children: openEntries })
    if (onAgents) entries.push({ label: 'Agents list', onSelect: () => onAgents(true) })
    if (onGear) {
      entries.push({ label: 'Org settings',
        title: 'the whole settings modal — hire defaults are a tab of it',
        onSelect: () => onGear(true) })
    }
    // bulk cheap compaction of every live agent (canvas/bulkcompact.tsx).
    // Each target still runs the normal op and its checks.
    entries.push('sep', {
      label: 'Compact all agents…', warning: true,
      title: 'Choose cheap or supported normal compaction for live agents; mid-turn agents are skipped',
      onSelect: () => setAskingCompactAll(true),
    })
    const targets = allAgents(map)
    const unhalt = targets.length > 0 && targets.every((n) => n.halt?.phase === 'halted')
    entries.push({ label: unhalt ? 'Unhalt all agents…' : 'Halt all agents…', danger: !unhalt,
      disabled: !targets.length, title: `${unhalt ? 'Release' : 'Halt'} all ${targets.length} live agents`,
      onSelect: () => setAskingHaltAll(unhalt) })
    entries.push({
      label: 'Retire all agents…', danger: true,
      title: 'retires every agent in the org at once; context is kept',
      onSelect: () => setAskingRetireAll(true),
    })
    return entries
  }
  return (
    // the mail glow is GONE (user ruling 2026-08-04): unread mail keeps its
    // count badge; the only thing that glows anywhere is an agent that needs
    // the user's answer (see .asking), echoed by the header ask icon
    // static edge-b: the eye only has bottom chips, so the nearest-edge
    // gate always resolves to them
    <div className={'sq user edge-b' + (guideHire ? ' first-use-hire' : '') + (focused ? ' desk eyeboard' : '')
      + (isDrop ? ' drop' : '')}
      /* the eye's context menu — NOT at switchboard focus, character for
         character the rule NodeSquare uses for its own desk: the open
         surface has chat text, mail rows and its own controls, and a
         right-click there must keep the browser's or the row's menu. */
      onContextMenu={(e) => { if (!focused) menu.open(e, menuEntries) }}
      /* the expanded hire strip folds when the pointer leaves the card, as an
         agent's (NodeSquare's expandedHireEdge) and a project's do (user
         2026-10-29 22:42Z); the first-use guide's token step keeps it open
         through `guideHire`, not through this state */
      onPointerLeave={() => setExpandedHire(false)}
      style={{
        transform: `translate(${pos.x}px, ${pos.y}px)`,
        width: focused ? eyeW : USER_W, height: USER_H,
        // symmetric expansion: the layout slot stays 124 wide, the card grows
        // both ways so the eye's center (and its edges) never move
        marginLeft: focused ? -(eyeW - USER_W) / 2 : 0,
        zIndex: focused ? 5 : undefined,
      }}
      // ROOT CAUSE (user bug 2026-09-03: "I can drag for a fraction of a
      // second, but my mouse lets go after only a few pixels of movement").
      // Unlike NodeSquare, the eye has no drag of its own to claim the
      // gesture for (it cannot be reparented), so this used to just track a
      // click-vs-drag threshold locally and call `onFocus` on release — and
      // stopped propagation getting there, unconditionally, for no reason
      // that behaviour needed. The eye sits centrally in the layout, a
      // natural place to grab to pan, and that stopPropagation killed the
      // pointerdown before it could ever reach the viewport's
      // background-pan handler: the camera never engaged, any apparent
      // motion was the settle/follow spring finishing on an unrelated
      // frame, and it flatlined the instant that settled — well before the
      // pointer stopped moving. Letting the gesture bubble is the fix, but
      // the viewport's onPointerDown also calls setPointerCapture on
      // itself, and once that capture is live this element's OWN
      // onPointerUp — a descendant of the capturing element — can never
      // fire again for this pointer. So the click-to-focus arbitration
      // moved to the viewport's onPointerUp (OrgCanvas.tsx), the same place
      // that already arbitrates a mobile tap; `onFocus` here now serves only
      // EyeDesk's "click empty desk space to recenter" below.
    >
      {/* the user's pool is infinite, so their bar fades out into the top
          instead of ending; hovering it reports the org's circulation
          (the tip is a sibling — the fade mask would swallow a child).
          It stays rendered at switchboard focus (user ruling): anchored to
          the card's left edge, it glides outward as the square expands. */}
      {(zoom == null || zoom >= Z_MINI) && <div className="cbar-inf-wrap">
            <div className="cbar-infinite" />
            <div className="cbar-tip">
              {/* fmtCredits: these three are SUMS of per-node holdings, so
                  with a fractional seat in the org they are exactly where
                  float drift would surface (0.1 + 0.2 = 0.30000000000000004) */}
              <div>circulation <b className="n-fill">{fmtCredits(stats.circ)}</b></div>
              <div>seats <b className="n-seat">{fmtCredits(stats.seats)}</b></div>
              <div>free <b className="n-free">{fmtCredits(stats.free)}</b></div>
            </div>
          </div>}
      <svg className="eye" viewBox="0 0 48 26">
        <path d="M 2 13 C 13 2, 35 2, 46 13 C 35 24, 13 24, 2 13 Z" />
        <circle className="iris" cx="24" cy="13" r="6.5" />
        <circle className="pupil" cx="24" cy="13" r="2.6" />
      </svg>
      {!focused && <div className="user-label">you</div>}
      {/* ⚠ STILL NOTHING ON THE SWITCHBOARD HEAD. The user had both icons
          removed from the zoomed-in view where the desks are (EyeDesk below)
          and that stands — these two are the OVERVIEW card's, and only with
          agent-card shortcuts turned on. The ⚙ opens GENERAL org settings,
          not the Hire defaults tab directly (user ruling 2026-09-11). */}
      {/* two-tier pip (user spec 2026-08-06): open asks outrank unread mail —
          the ask count wears the vibrant pulsing form, plain unread the
          muted one */}
      {!focused && showShortcuts && onInbox && <button className="eye-inbox"
        title={pip?.title ?? userMailboxTitle(classicView).toLowerCase()} aria-label="your inbox"
        onPointerDown={(e) => e.stopPropagation()}
        onClick={(e) => { e.stopPropagation(); onInbox() }}>
        {/* the user mailbox panel's own icon (dm/mailboxicon.tsx) */}
        <MailboxIcon />
        {pip && <span className={'count' + (pip.urgent ? ' asks' : '')}>
          {pip.count}</span>}
      </button>}
      {!focused && showShortcuts && onGear && <button className="eye-gear"
        title="org settings" aria-label="org settings"
        onPointerDown={(e) => e.stopPropagation()}
        onClick={(e) => { e.stopPropagation(); onGear() }}><SettingsIcon fontSize="inherit" /></button>}
      {/* real seat costs in the hover hints — a literal 0 was technically true
          (infinite pool) but read as wrong next to every other card. The
          chips survive switchboard focus too (user spec) — hiring is never
          out of reach. */}
      {/* soleHire: the eye carries no side or top sets (see the static edge-b
          above), so its subordinate badge stands alone and needs no role word
          to tell it apart from anything */}
      <SpawnChips onSpawn={onSpawn} seats={seats}
        soleHire codexHire={codexHire}
        claudeHire={claudeHire} onNoHarness={onNoHarness}
        antigravityHire={antigravityHire} openrouterHire={openrouterHire} langserverHire={langserverHire} museHire={museHire}
        zoom={focused ? undefined : zoom} expanded={expandedHire || guideHire}
        onProject={onNewProject}
        onToggleExpanded={() => setExpandedHire((v) => !v)} />
      {focused && (
        <EyeDesk map={map} op={op} slug={slug} toast={toast} deskEligible={deskEligible}
          onGeneralContextMenu={(e) => menu.open(e, menuEntries)}
          /* `onFocus` IS `centerOn(USER)` — the very glide an unfocused eye
             gets from the click below. Re-centring is that same action asked
             for again, so it is the same callback, not a second one that
             could drift from it. */
          onRecenter={onFocus}
          eyeW={eyeW} posX={posX} onJump={onJump}
          compactAt={compactAt} maxTop={maxTop} pxc={pxc}
          onMailLink={onMailLink} onWorkLink={onWorkLink} onOpenDoc={onOpenDoc}
          onNodeLineage={onNodeLineage} onNodeConfig={onNodeConfig}
          pinnedIds={pinnedIds} onShowPin={onShowPin} />
      )}
      {menu.node}
      {askingHaltAll !== null && createPortal(
        <AgentBatchHaltConfirm targets={allAgents(map)} unhalt={askingHaltAll}
          scope="all agents in this organization" op={op} toast={toast}
          close={() => setAskingHaltAll(null)} />, document.body)}
      {/* The SAME confirmation and the SAME call the org-settings button
          makes — one action with two doors, not two implementations that
          could come to disagree about what "retire all" means. Portaled to
          <body> like NodeSquare's: this card lives inside the world
          transform, where a position:fixed dialog would resolve against the
          SCALED ancestor and render enormous. */}
      {askingRetireAll && createPortal(
        <ConfirmModal title="dissolve ALL agents?"
          body="Every agent in the entire org is retired at once. Context is kept; rehire brings any of them back."
          confirmLabel="dissolve all"
          onConfirm={() => dissolveAll(slug)
            .then((r) => toast([`dissolved ${r.nodes} node(s), freed ${fmtCredits(r.freed)} credits`]))
            .catch((e: Error) => toast([`error: ${e.message}`]))}
          close={() => setAskingRetireAll(false)} />, document.body)}
      {askingCompactAll && createPortal(
        <BulkCompactConfirm title="Compact all agents?" slug={slug}
          scope="all agents" targets={allAgents(map)} op={op} toast={toast}
          close={() => setAskingCompactAll(false)} />, document.body)}
    </div>
  )
}

// ---------------------------------------------------------- the switchboard
// Focusing the eye opens SIDE-BY-SIDE live chats with every agent that has a
// direct line to the user — top-level agents plus user-audience holders
// (user spec). Tabs stay visible at all times; chats minimize/maximize to
// manage crowding. A line that exists via an audience grant carries an ✕:
// closing that tab RESCINDS the grant (top-level lines are permanent).
interface EyeDeskProps {
  onGeneralContextMenu?: (event: MouseEvent) => void
  /** the panels' `eligible` (UserNode's `deskEligible`); absent means eligible */
  deskEligible?: boolean
  map: Map<string, CanvasNode>
  op: OpFn
  slug: string
  toast: ToastFn
  eyeW: number
  posX: (id: string) => number
  onJump?: (id: string) => void
  compactAt?: number
  maxTop?: number
  pxc?: number
  onMailLink: MailLinkFn
  onWorkLink: WorkLinkFn
  /** FR-03: open a presented document in the in-page reader */
  onOpenDoc?: (id: string) => void
  /** the panel headers mirror the desk header identically (user spec
   *  2026-08-19) — the gen badge and the gear need the same per-node
   *  targets the full desk gets */
  onNodeLineage?: (id: string) => void
  onNodeConfig?: (id: string) => void
  /** user bug 2026-08-26: clicking a focused AGENT's desk re-centres the
   *  camera on it (`.desk-over`'s onClick, desk.tsx). The switchboard is the
   *  eye's desk and already wore the same `.desk-over` class — but it is
   *  built here, separately, and never got the same handler. So it re-centred
   *  only while it was NOT already focused. Same gesture, same result. */
  onRecenter?: () => void
  /** user ruling 2026-09-05: an agent PINNED to screenspace already has a live
   *  chat on screen, so the switchboard must not mount a SECOND one. Its tab
   *  stays in the row and raises the existing window instead. */
  pinnedIds?: ReadonlySet<string>
  onShowPin?: (id: string) => void
}

/** THE SWITCHBOARD OPENS WITH THE CHATS ON SCREEN, THE REST FOLLOW. Every direct line's desk used to be built in one go
 *  when the camera arrived: with 37 lines that was a single task of up to 600 ms, in which nothing moved (measured
 *  2026-12-25). The first ones are drawn at once; each further one waits here for a frame to be painted, and its panel
 *  stands there empty until then, at its full width, so nothing shifts. A frame draws as many as fit in FRAME_MS, at
 *  least one. Once none is waiting there is no waiting any more: a chat opened from its tab appears at once.
 *  Each panel keeps its own state, so its turn redraws that panel and not the whole switchboard. */
export class PanelQueue {
  static readonly FRAME_MS = 12
  done = false
  private readonly waiting = new Map<object, { at: number; draw: () => void }>()
  private scheduled = false
  wait(at: number, draw: () => void): () => void {
    const id = {}
    this.waiting.set(id, { at, draw })
    this.schedule()
    return () => { this.waiting.delete(id) }
  }
  /** after the switchboard's own mount: with every chat on screen nothing ever waits */
  settle() { if (!this.waiting.size) this.done = true }
  private schedule() {
    if (this.scheduled) return
    this.scheduled = true
    // after the paint, not before it: a frame callback alone would build the next desk ahead of the frame it waits for
    requestAnimationFrame(() => { setTimeout(() => this.turn(), 0) })
  }
  private turn() {
    this.scheduled = false
    const start = performance.now()
    do {
      const next = [...this.waiting].sort((a, b) => a[1].at - b[1].at)[0]
      if (!next) break
      this.waiting.delete(next[0])
      flushSync(next[1].draw)
    } while (performance.now() - start < PanelQueue.FRAME_MS)
    if (this.waiting.size) this.schedule(); else this.done = true
  }
}

function EyePanel({ queue, at, first, children }: { queue: PanelQueue; at: number; first: number; children: ReactNode }) {
  const [drawn, setDrawn] = useState(() => queue.done || at < first)
  // its place in the row when it began to wait; a panel closed further left must not send it to the back again
  const place = useRef(at)
  useEffect(() => drawn ? undefined : queue.wait(place.current, () => setDrawn(true)), [queue, drawn])
  return <div className="eye-panel" aria-busy={!drawn || undefined}>{drawn && children}</div>
}

export function EyeDesk({ map, op, slug, toast, deskEligible = true,
  eyeW, posX, onJump, compactAt, maxTop, pxc,
  onMailLink, onWorkLink, onOpenDoc, onNodeLineage, onNodeConfig, onRecenter,
  pinnedIds, onShowPin, onGeneralContextMenu }: EyeDeskProps) {
  const isPinned = (id: string) => !!pinnedIds?.has(id)
  const agents = [...map.values()].filter((n) =>
    n.id !== USER && n.id !== DRAFT && n.kind !== 'project' && n.state === 'live' && !n.isBearerOf
    && (isTopLevel(n, map) || n.audiences_held?.includes(USER)))
    // tab order mirrors the tree's left→right spatial order (user ruling)
    .sort((a, b) => (posX?.(a.id) ?? 0) - (posX?.(b.id) ?? 0))
  const [minned, setMinned] = useState<Set<string>>(() => {
    try {
      return new Set(JSON.parse(localStorage.getItem('orgtree-eyemin-' + slug)
        || '[]') as string[])
    } catch { return new Set() }
  })
  const toggle = (id: string) => setMinned((s) => {
    const n = new Set(s)
    if (n.has(id)) n.delete(id); else n.add(id)
    localStorage.setItem('orgtree-eyemin-' + slug, JSON.stringify([...n]))
    return n
  })
  // №24: a NEW direct line arrives MINIMIZED with its tab lit — the shipped
  // coordinator charter grants an audience after every hire, and each grant
  // used to shove another full-width panel into the row automatically.
  // `seen` persists beside `min` (review): a bare ref only worked while
  // EyeDesk stayed mounted, so any grant landing with the camera away
  // rendered open anyway
  const seenIds = useRef<Set<string> | null>(null)
  if (seenIds.current === null) {
    try {
      const stored = localStorage.getItem('orgtree-eyeseen-' + slug)
      seenIds.current = stored ? new Set(JSON.parse(stored) as string[]) : null
    } catch { seenIds.current = null }
  }
  const idsKey = agents.map((a) => a.id).join(',')
  // Auto-open (user 2026-09-01, OPTIONAL and OFF by default): while the user
  // is actually AT the switchboard — this surface only mounts focused — a NEW
  // direct line (hired with a user audience, or an existing agent granted
  // one) may open its panel immediately instead of arriving minimized, IF one
  // more panel still fits without horizontal scrolling. The first effect run
  // after mount is the catch-up pass for lines that arrived while the camera
  // was away; those keep №24's arrive-minimized rule — "at the same time
  // they're hired" is the user's condition, and a mount is not that moment.
  const [autoOpen, setAutoOpen] = useState<boolean>(() => {
    try { return localStorage.getItem('orgtree-eyeauto-' + slug) === '1' }
    catch { return false }
  })
  const liveRun = useRef(false)
  useEffect(() => {
    const ids = new Set(idsKey ? idsKey.split(',') : [])
    if (seenIds.current) {
      const fresh = [...ids].filter((id) => !seenIds.current!.has(id))
      if (fresh.length) {
        // №24's own minimums — 420px panel min-width, 10px gaps — measured
        // against the same inner width the row lays out in. Conservative on
        // purpose: auto-open must never CAUSE the scroll it is gated on.
        const openNow = agents.filter((a) => !fresh.includes(a.id)
          && !minned.has(a.id)).length
        const fits = (already: number) =>
          (already + 1) * 420 + already * 10 <= innerW - 24
        let opened = 0
        const toMin: string[] = []
        for (const id of fresh) {
          if (liveRun.current && autoOpen && fits(openNow + opened)) opened += 1
          else toMin.push(id)
        }
        if (toMin.length) {
          setMinned((s) => {
            const n = new Set(s)
            toMin.forEach((id) => n.add(id))
            localStorage.setItem('orgtree-eyemin-' + slug, JSON.stringify([...n]))
            return n
          })
        }
      }
    }
    liveRun.current = true
    seenIds.current = ids
    try {
      localStorage.setItem('orgtree-eyeseen-' + slug, JSON.stringify([...ids]))
    } catch { /* private mode */ }
    // agents/minned/innerW/autoOpen are read at the moment a NEW ID LANDS —
    // only the id set may trigger this, or every resize/toggle would re-run
    // the arrival rule on lines that already arrived
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [idsKey, slug])
  // ⚠ PINNED IS A SEPARATE FILTER FROM `minned`, NOT A WRITE INTO IT. A pin
  // borrows the panel; it must not consume the reader's own open/minimized
  // choice, so unpinning restores exactly the tab state they left. The chat
  // itself is the same component either way and its draft and scroll are
  // persisted per node id (desk.tsx №2), not per surface.
  const open = agents.filter((a) => !minned.has(a.id) && !isPinned(a.id))
  // the inner virtual panel matches the card interior through the desk scale.
  // DESK_SCALE/deskDpi are shared so this stays in step with .desk-inner's
  // transform — the same equation used to be written out here AND in the CSS
  const innerW = Math.round((eyeW - 4) / (DESK_SCALE * deskDpi()))
  // the row shows panels of at least 420px with 10px between them; one more, for the one cut off at the edge
  const first = Math.max(1, Math.ceil(innerW / 430))
  const [queue] = useState(() => new PanelQueue())
  useEffect(() => { queue.settle() }, [queue])
  return (
    <div className="desk-over eye-desk" onWheel={(e) => e.stopPropagation()}
      onPointerDown={(e) => e.stopPropagation()}
      /* recenter-on-click, character-for-character the guard `.desk-over`
         uses in desk.tsx — never steal a click meant for a control, never
         fight a text selection in progress. Deliberately ONE handler on the
         switchboard root rather than one per panel: the panels are `bare`
         (no overlay wrapper, by design — a second one would double-scale),
         so their clicks bubble to here and land on the eye, which is the
         focused thing. The per-agent jump stays reachable because it is a
         `button` (`.cc-name-jump`) and the guard excludes buttons. */
      onClick={(e) => {
        if ((e.target as Element).closest(
          'button, input, textarea, select, a, label, [role="button"], [contenteditable="true"], .mailrow, .eff-pop, .askcard')) return
        if (window.getSelection()?.toString()) return
        onRecenter?.()
      }}>
      <div className="desk-inner desk-body eye-inner" style={{ width: innerW }}>
        {/* one row (user spec 2026-07-31): the "you · N direct lines" label
            was dead space — the TABS live in the head now, beside the eye */}
        <div className="eye-head" onContextMenu={onGeneralContextMenu}>
          <svg className="eye eye-mini" viewBox="0 0 48 26">
            <path d="M 2 13 C 13 2, 35 2, 46 13 C 35 24, 13 24, 2 13 Z" />
            <circle className="iris" cx="24" cy="13" r="6.5" />
            <circle className="pupil" cx="24" cy="13" r="2.6" />
          </svg>
          <div className="eye-tabs">
          {agents.map((a) => (
            <span key={a.id} data-copy-agent-name={a.id} {...agentNavProps(a.id)} className={'eye-tab'
              + (isPinned(a.id) ? ' pinned' : minned.has(a.id) ? '' : ' on')}>
              {/* The tab name selects its panel. Agent navigation belongs
                  only to the separate jump button (user 2026-09-10). */}
              <button className="eye-tab-main" type="button"
                title={isPinned(a.id)
                  ? 'this chat is open in a pinned window — click to raise it'
                  : minned.has(a.id) ? 'open this chat' : 'minimize this chat'}
                onClick={() => isPinned(a.id) ? onShowPin?.(a.id) : toggle(a.id)}>
                <span className="eye-tab-id">
                  <AgentName id={a.id} tier={a.tier} />
                </span>
                {isPinned(a.id) && <PinIcon fontSize="inherit" />}
                {a.busy && <DestinationBusy tier={a.tier} />}
                {/* the unread count wears the TAB AGENT's provider — the same
                    hue as its working spinner beside it, never a global tint */}
                {(a.mail_pending ?? 0) > 0 &&
                  <b className={'eye-count prov-' + providerOf(a.tier ?? '')}>
                    {a.mail_pending}</b>}
                {/* a glyph of its own, or the control is an empty box for an
                    idle agent with no mail */}
                {!isPinned(a.id) &&
                  <FullscreenIcon className="eye-tab-panel-glyph" fontSize="inherit" />}
              </button>
              {onJump && <button className="eye-tab-jump" type="button" {...agentNavProps(a.id, true)}
                title={`jump to ${a.id}`} aria-label={`jump to ${a.id}`}
                onClick={() => onJump(a.id)}>
                <FocusIcon fontSize="inherit" />
              </button>}
              {/* ✕ only on audience-granted lines; closing RESCINDS the grant
                  (user spec) — top-level lines have no ✕, they are intrinsic */}
              {!isTopLevel(a, map) && (a.audiences_explicit ?? a.audiences_held)?.includes(USER) &&
                <button className="eye-tab-x"
                  title="close this line (rescinds its audience with you)"
                  onClick={() => audienceAction(slug, 'revoke', a.id, USER)
                    .then(() => toast([`audience ${a.id} → you rescinded`]))
                    .catch((e: Error) => toast([`error: ${e.message}`]))}>
                  <CloseIcon fontSize="inherit" /></button>}
            </span>
          ))}
          {!agents.length &&
            <span className="dim">no direct lines yet — top-level hires and user-audience holders appear here</span>}
          </div>
          {/* no spacer here (user bug 2026-08-05): .eye-tabs already has
              flex:1, and a second flex:1 sibling split the header 50/50 so
              the tab strip wrapped at half width */}
          <button className={'cc-icon eye-auto' + (autoOpen ? ' on' : '')}
            title={autoOpen
              ? 'auto-open new direct lines: on — a line hired with (or '
                + 'granted) a user audience opens its panel immediately '
                + 'while another panel still fits without scrolling; '
                + 'click to turn off'
              : 'auto-open new direct lines: off — new lines arrive as '
                + 'minimized tabs; click to turn on'}
            aria-pressed={autoOpen}
            onClick={() => setAutoOpen((v) => {
              const next = !v
              try {
                localStorage.setItem('orgtree-eyeauto-' + slug,
                  next ? '1' : '0')
              } catch { /* private mode */ }
              return next
            })}>auto</button>
          {/* the ✉ and ⚙ that sat here are gone — see UserNode above for
              where each capability lives now. `auto` is the only head
              control left, and it is not one of the two the user named. */}
        </div>
        <div className="eye-panels">
          {open.map((a, i) => (
            <EyePanel key={a.id} queue={queue} at={i} first={first}>
              <DeskChat node={a} map={map} op={op} slug={slug}
                eligible={deskEligible} openIn="card"
                toast={toast} bare compact compactAt={compactAt}
                onJump={onJump} maxTop={maxTop} pxc={pxc} onMailLink={onMailLink}
                onWorkLink={onWorkLink}
                onOpenDoc={onOpenDoc}
                onLineage={onNodeLineage ? () => onNodeLineage(a.id) : undefined}
                onConfig={onNodeConfig ? () => onNodeConfig(a.id) : undefined} />
            </EyePanel>
          ))}
          {/* the empty state has to name the RIGHT absence: "every chat is
              minimized" is a lie when they are pinned, and the reader would go
              looking for a tab to un-minimize that does not exist */}
          {!open.length && agents.length > 0 &&
            <div className="dim pad">{
              agents.every((a) => isPinned(a.id))
                ? 'every chat is open in a pinned window — click a tab to raise one'
                : agents.some((a) => isPinned(a.id))
                  ? 'every chat is minimized or pinned — click a tab above'
                  : 'every chat is minimized — click a tab above'
            }</div>}
        </div>
      </div>
    </div>
  )
}

interface SpawnChipsProps {
  onSpawn: (tier: string) => void
  seats: Record<string, number>
  /** F-03: render as a vertical column on this edge — the chips hire a
   *  COWORKER (same superior, placed to that side), not a report.
   *  FR-25: 'top' is the third variant — a horizontal row above the card
   *  whose hire SPLICES IN as the anchor's new superior. */
  side?: 'left' | 'right' | 'top'
  /** this is the ONLY hire badge on its card, so the tooltip drops the role
   *  word (user 2026-08-28: "under the overseer badge, where only the
   *  subordinate hire badges appear, make the text just say 'hire a haiku
   *  (-1)'"). The role exists to separate three badges sitting side by side;
   *  where one appears alone it names a choice that cannot be got wrong.
   *
   *  ⚠ Passed ONLY by UserNode, deliberately. The overseer is not the only
   *  card that shows a lone subordinate badge — the front of a CROWD pile is
   *  another (live leaf reports of a >8-report team; `pile` suppresses the
   *  side and top sets while the bottom set survives). The user described the
   *  overseer and justified it by the lone badge, and those are not the same
   *  predicate, so this implements what they asked for. If they later want it
   *  general, pass this at the crowd front too — one line, and this comment
   *  is why it was not done unasked. */
  soleHire?: boolean
  /** FR-15 M8: the codex family's hire state, from the /api/providers
   *  payload (threaded from OrgCanvas). undefined = payload not loaded —
   *  degrade to the disabled preview, never to hidden (`familyOffer`). */
  codexHire?: HireState | null
  /** D-189: the antigravity family's hire state, same contract. */
  antigravityHire?: HireState | null
  /** the OpenRouter family (2026-09-02), same contract; its TIERS come from
   *  the shared registry (`openrouterTierIds`), filled by the same payload */
  openrouterHire?: HireState | null
  langserverHire?: HireState | null
  museHire?: HireState | null
  /** D-199: ...and Claude's, which nothing used to ask for. Same contract:
   *  absent means "not known yet", not "not installed". */
  claudeHire?: HireState | null
  /** D-199: open the accounts panel — the route out of the no-harness state.
   *  Optional: a surface that cannot open it simply renders the badge inert
   *  rather than lying about being clickable. */
  onNoHarness?: () => void
  /** At far map zoom the screen-constant family cluster exceeds its card.
   *  Keep its provider/tier selection intact, but stage it behind one neutral
   *  outward-pointing control until the user asks to see it. */
  /** current canvas scale: compactness is a fit comparison, not a fixed zoom */
  zoom?: number
  expanded?: boolean
  onToggleExpanded?: () => void
  /** the tier already chosen, drawn as selected (Quick chat's model picker) */
  selected?: string
  /** A non-hiring surface reuses the tokens with its own action wording. */
  tokenTitle?: (tier: string) => string
  /** Quick chat can narrow the model menu to its current account/credit eligibility. */
  allowedTiers?: string[]
  /** the PROJECT token (user 2026-10-16 21:02Z): a light grey square with a
   *  folder in place of a tier letter, outermost on its strip, free. It opens
   *  the new-project form for this edge (docs/rust-engine/PROJECT-NODES.md). */
  onProject?: () => void
}

/** a hire badge's seat cost: `(-N)`, the user's own notation, and `(free)`
 *  for a tier that seats at no cost (a language model server priced 0), never
 *  `(-0)` (coordinator ruling 2026-10-10) */
const costBadge = (seat: number): string => {
  const n = fmtCredits(seat)
  return n === '0' ? '(free)' : `(-${n})`
}

export const SpawnChips = memo(function SpawnChips({ onSpawn, seats, side, soleHire,
  codexHire, antigravityHire, claudeHire, openrouterHire, langserverHire, museHire: museHireProp, onNoHarness, zoom,
  expanded = false, onToggleExpanded, selected, tokenTitle, allowedTiers, onProject }: SpawnChipsProps) {
  // re-render on the "show legacy models" flip — `codexTierOffer` reads it
  useShowLegacyModels()
  // and when tier limit warnings change
  useHireTierLimitWarnings()
  // the Muse family's state, adopted from the canvas's providers poll
  const adoptedMuseHire = useMuseHire()
  const museHire = museHireProp ?? adoptedMuseHire
  const chip = (t: string, letter: string | undefined) => {
    const seat = seats[t] ?? anyTierSeat(t)
    // the tooltip names the tier the way the user reads it everywhere else:
    // an OpenRouter favorite by its model (`claude-sonnet-5`), never by its
    // `or-…` tier id (user ask 2026-09-03)
    const name = tierLabel(t)
    const limitWarn = tokenTitle ? null : hireTierLimitWarning(t)
    const role = soleHire ? ''
      : ` ${side === 'top' ? 'superior' : side ? 'coworker' : 'subordinate'}`
    return (
      <button key={t} className={'letter-chip t-' + t + (legacyMark(t) ? ' legacy' : '') + (selected === t ? ' sel' : '') + (limitWarn ? ' limit-warn' : '')}
        aria-pressed={selected === undefined ? undefined : selected === t}
        data-first-use={soleHire && selected === undefined ? 'token' : undefined}
        title={
          tokenTitle?.(t) ?? (limitWarn
            ? `hire ${/^[aeiou]/.test(name) ? 'an' : 'a'} ${name}${role} (${seatCostLabel(seat)})${legacyMark(t)} — ${limitWarn}`
            : `hire ${/^[aeiou]/.test(name) ? 'an' : 'a'} ${name}${role} ${costBadge(seat)}${legacyMark(t)}`)}
        onClick={(e) => { e.stopPropagation(); onSpawn(t) }}>
        {letter}
      </button>
    )
  }
  // D-199: one disabled chip, for a family that IS installed but signed out.
  // The reason is the payload's own (`run codex login`, `run claude once`),
  // so the remedy the user reads here is the remedy the accounts panel and
  // the server's refusal name too. Seat cost sits beside the tier name in
  // plain words ("free", "1 credit", "2 credits"), never a trailing "(-2)".
  const outChip = (t: string, letter: string | undefined, label: string,
                   hire: HireState | null | undefined, seat: number) => (
    <button key={t} disabled className={'letter-chip t-' + t + ' codex-preview'}
      title={`${tierLabel(t)} (${seatCostLabel(seat)}) — ${label}; `
        + hireTierDisabledReason(t, hire, label)}>
      {letter}
    </button>
  )
  // PROVIDER ROWS (user spec 2026-08-28): each provider's chips on their own
  // row (own COLUMN on the coworker edges), the families sorted INWARD-TO-
  // OUTWARD by how many model tiers each has available, highest count
  // nearest the card (user refinement 2026-08-28: "sort the provider rows
  // inward-to-outward by number of available model tiers, highest to
  // lowest"). The same inward-first list rendered on opposite edges is what
  // makes top/bottom mirror about x and left/right about y — in DOM terms
  // the list is REVERSED exactly on the edges where "first" points away
  // (top's stack grows upward, left's grows outward).
  //
  // D-199: ONE RULE PER FAMILY, THE SAME ON EVERY STRIP. `familyOffer` decides
  // offer/disable/hide (shared.ts owns it; do not re-derive it here or in
  // anything wrapping this). What this replaced was three different rules:
  // codex and antigravity showed a disabled preview on the subordinate strip but
  // vanished from the side and top strips (`!side`), so one provider was
  // visible on one edge of a card and absent from another — and Claude was
  // never asked at all, which is the bug the user reported.
  const fams: { key: string; tiers: string[]; body: ReactNode }[] = []
  const fam = (key: string, tiers: string[], letters: Record<string, string>,
               label: string, hire: HireState | null | undefined,
               seatOf: (t: string) => number): void => {
    // a family with no tiers has nothing to offer or to explain — only the
    // OpenRouter registry can be empty (no favorites picked yet), and an
    // empty row must not count as "a harness exists" for the no-harness
    // fallback below
    if (!tiers.length) return
    const offer = familyOffer(hire)
    if (offer === 'hide') return
    // a LEGACY codex token (gpt-reserve, item 12) is 'hide' from
    // `codexTierOffer` unconditionally: it is not a tier any more, and a
    // hidden tier leaves the row completely rather than sitting in it
    // disabled (user ruling 2026-09-02 — "dont just grey out the reserve
    // token. remove it entirely").
    // the one per-tier verdict every hire surface reads (`hireTierOffer`): a
    // Codex legacy token, Gemini Pro (legacy toggle) and Argon/Krypton/Neon/Carbon (only
    // once agy lists it), a Muse tier only while the account's own catalog
    // lists it, an opt-in legacy tier of another family, and a tier every
    // signed-in account is at its limit for (greyed, with its own reason).
    // A caller with its own list of what can run (`allowedTiers`, the desk's
    // model picker) is not a hire: it goes by the family and its list alone.
    const offerOf = (t: string) => (allowedTiers ? modelTierOffer(key, hire, t) : hireTierOffer(key, hire, t))
    // ⚠ FILTERED BEFORE `tiers` IS STORED, because the inward-first sort below
    // orders families by "number of available model tiers" — a hidden chip
    // that still counted would push Codex inward for a row it does not render.
    // User 2026-10-14: cheapest token first WITHIN each provider row/column.
    // Sort the filtered copy by the same seat lookup used by these tokens;
    // stable ties retain the incoming catalog order, including OR/LS rows.
    // Provider grouping/count order and dearest-first selectors are separate.
    const offered = tiers.filter((t) => offerOf(t) !== 'hide'
      && (signedOutHire(hire) || !allowedTiers || allowedTiers.includes(t)))
    const vis = key === 'antigravity'
      ? orderAntigravityTiers(offered, seatOf, 'asc')
      : offered.sort((a, b) => seatOf(a) - seatOf(b))
    // every tier hid: the same nothing-to-offer case as an empty family above
    if (!vis.length) return
    fams.push({
      key, tiers: vis,
      body: vis.map((t) => (
        offerOf(t) === 'offer'
          ? chip(t, letters[t])
          : outChip(t, letters[t], label, hire, seatOf(t))
      )),
    })
  }
  fam('claude', TIERS, TIER_LETTER, 'Claude', claudeHire,
      (t) => seats[t] ?? TIER_SEAT[t] ?? 0)
  fam('codex', CODEX_TIERS, CODEX_TIER_LETTER, 'Codex', codexHire,
      (t) => seats[t] ?? CODEX_TIER_SEAT[t] ?? 0)
  fam('antigravity', ANTIGRAVITY_TIERS, ANTIGRAVITY_TIER_LETTER, 'Antigravity', antigravityHire,
      (t) => seats[t] ?? ANTIGRAVITY_TIER_SEAT[t] ?? 0)
  fam('muse', MUSE_TIERS, MUSE_TIER_LETTER, 'Muse', museHire,
      (t) => seats[t] ?? MUSE_TIER_SEAT[t] ?? 0)
  // the OpenRouter family (2026-09-02): its tiers are the user's favorites,
  // read from the shared registry the providers payload fills; the letters
  // were written into TIER_LETTER by the same call.
  fam('openrouter', openrouterTierIds(), TIER_LETTER, 'OpenRouter',
      openrouterHire, (t) => seats[t] ?? anyTierSeat(t))
  // the Language model server family: the models offered on the user's own servers,
  // from the registry the same payload fills
  fam('langserver', langserverTierIds(), TIER_LETTER, 'Language model servers',
      langserverHire, (t) => seats[t] ?? anyTierSeat(t))
  fams.sort((a, b) => b.tiers.length - a.tiers.length)   // inward-first
  const providersOff = [claudeHire, codexHire, antigravityHire, openrouterHire, langserverHire, museHire]
    .some((h) => h?.userEnabled === false)
  // D-199, the state a brand-new user on a fresh machine hits FIRST: no
  // provider is installed, so every family hid and the strip would render
  // empty. An empty hover strip is indistinguishable from a broken one, so
  // this says what happened and points at the one place that can fix it.
  // Deliberately a `fams` ENTRY rather than a branch around the strip: the
  // far-zoom compact control wraps whatever `fams` produced, so shaping the
  // empty state as a family means that control expands it like any other row
  // instead of collapsing to a dead arrow.
  if (!fams.length)
    fams.push({
      key: 'none', tiers: [],
      body: (
        <button className="hs-none" disabled={!onNoHarness}
          onClick={(e) => { e.stopPropagation(); onNoHarness?.() }}
          title={(providersOff
            ? 'agent providers are off in App settings → Providers'
            : 'no agent harness found on this machine — install or sign in '
              + 'to Claude Code, Codex or Antigravity')
            + (onNoHarness ? ' (opens App settings)' : '')}>
          {providersOff ? 'providers off' : 'no harness'}
        </button>
      ),
    })
  // the project token rides its own row, outermost: a project is not a model
  // and costs nothing, so it never counts among the providers above
  if (onProject) {
    fams.push({
      key: 'project', tiers: ['project'],
      body: (
        <button key="project" className="project-token" aria-label="create a project"
          title={'create a project'
            + (soleHire ? '' : side === 'top' ? ' above, holding this node' : side ? ' beside' : ' under this node')
            + ' (free, structural)'}
          onClick={(e) => { e.stopPropagation(); onProject() }}>
          <FolderIcon fontSize="inherit" />
        </button>
      ),
    })
  }
  // Keep the hooks below unconditional: provider availability can change
  // after its payload loads, including into or out of this empty residual.
  const hasFamilies = fams.length > 0
  const away = side === 'top' || side === 'left'   // "first" points away
  if (away) fams.reverse()
  /* D-200 / user fit rule: counter-scaled badges retain their 22px screen
     width while the card gets narrower with zoom. Collapse only when the
     WIDEST provider row no longer fits inside the actual 124px node panel.
     `fams` is the provider gate's live result, so a one-provider machine gets
     its own later crossover and a no-harness row (tiers: []) never needlessly
     collapses.

     The two figures below mirror the shipped `.hsof button` width and
     `.hs-fam` gap. They are dimensions, not a zoom threshold. A 4px deadband
     avoids a wheel resting on the exact boundary making the control flicker:
     compact enters after a 4px overflow and exits after 4px of free room. */
  const HIRE_BUTTON_PX = 22, HIRE_GAP_PX = 4, FIT_DEADBAND_PX = 4
  const widestFamilyPx = Math.max(0, ...fams.map((f) =>
    f.tiers.length * HIRE_BUTTON_PX + Math.max(0, f.tiers.length - 1) * HIRE_GAP_PX))
  const fitDelta = (zoom == null ? Infinity : NODE_W * zoom - widestFamilyPx)
  const farCompactRef = useRef(fitDelta <= 0)
  const farCompact = farCompactRef.current
    ? fitDelta < FIT_DEADBAND_PX
    : fitDelta <= -FIT_DEADBAND_PX
  farCompactRef.current = farCompact
  // A FINGER ON THE CARD IS THE CARD'S (USER 2026-12-03 m1fd6a7b1604e, touch at far zoom). Chromium's touch
  // adjustment hands a tap near a card's edge to a hire button beside it (own or neighbour): pointerdown and
  // click target this strip although clientX/Y, the real finger, are on a card body. Resolve the card under
  // (clientX, clientY) via elementsFromPoint, redispatch a clean card pointerdown there (so OrgCanvas's
  // startNodeDrag button check and pointer capture target that card), and drop the follow-up touch click here.
  // Mouse input is never adjusted and keeps exactly what it hits.
  const cardTouch = useRef(false)
  if (!hasFamilies) return null
  const direction = side === 'left' ? '←' : side === 'right' ? '→'
    : side === 'top' ? '↑' : '↓'
  const rows = (!farCompact || expanded)
    ? fams.map((f) => <div className="hs-fam" key={f.key}>{f.body}</div>)
    : null
  const expand = farCompact && (
    <button className="hire-expand letter-chip" type="button" aria-expanded={expanded}
      title={expanded ? 'hide hire tiers' : 'show hire tiers'}
      aria-label={expanded ? 'hide hire tiers' : 'show hire tiers'}
      onClick={(e) => { e.stopPropagation(); onToggleExpanded?.() }}>
      {direction}
    </button>
  )
  return (
    <div className={'hsof' + (side ? ` side side-${side[0]}` : '')
      + (farCompact ? ' hire-compact' : '')
      + (farCompact && expanded ? ' is-expanded' : '')}
      onPointerDown={(e) => {
        const card = touchCardForHireStrip(e)
        cardTouch.current = card !== null
        if (card) redirectTouchToCard(e, card)
        else e.stopPropagation()
      }}
      onClickCapture={(e) => {
        if (!cardTouch.current) return
        cardTouch.current = false
        if (isSyntheticZeroClick(e)) return
        e.stopPropagation()
        e.preventDefault()
      }}
      /* a PRESS must not focus a token (user report 2026-10-01): the card
         reveals its far-zoom name while anything in it has focus (nameFocus,
         `.sq.mini:focus-within`), so a pressed arrow kept the name up after
         the pointer left, dragged or not. The click still fires, and Tab
         still focuses the buttons for keyboard users. */
      onMouseDown={(e) => e.preventDefault()}>
      {away && rows}
      {expand}
      {!away && rows}
    </div>
  )
})
// Every credit bar is DIRECTLY drag-adjustable (user ruling — no ± buttons):
// draft bars set the pending grant, live bars commit a reallocate on release.
// `min` floors a live bar at its committed amount; `max` caps at parent free.
// The bar spans seat+grant; the SEAT block sits at its foot (credits are
// incompressible — a node's whole holding is visible mass).
interface CreditBarProps {
  seat?: number
  grant: number
  committed: number
  segments?: { seat: number; grant: number }[]
  draftMode?: boolean
  min?: number
  max?: number
  maxGhost?: boolean
  onDragValue?: (v: number) => void   // draftMode: the pending grant
  onCommit?: (delta: number) => void  // live: reallocate on release
  zoom: number
  pxc: number
  /** F-05 counter-offer: the agent's CURRENT grant. The tip shows the offer's
   *  ±delta against it and an I-bar brackets the difference, so the size of
   *  the concession is visible rather than arithmetic. */
  baseline?: number
  /** draftMode drag released — the ask card runs its dry-run preview here */
  onRelease?: () => void
}

export function CreditBar({ seat = 0, grant, committed, segments = [], draftMode,
  min = 0, max, maxGhost, onDragValue, onCommit, zoom, pxc,
  baseline, onRelease }: CreditBarProps) {
  const [drag, setDrag] = useState<{ y0: number; g0: number; val: number } | null>(null)          // {y0, g0, val}
  const cur = drag && !draftMode ? drag.val : grant
  const seatLen = seat * pxc
  const len = Math.max(6, (seat + cur) * pxc)
  const start = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!draftMode && !onCommit) return
    // §6 of the mobile spec: drag-to-reallocate is desktop-only by design —
    // precision is ~2px per credit and a finger cannot resolve one credit.
    // Touch devices get the ask card's stepper instead; the bar stays a
    // read-only gauge under a finger.
    if (isMobile) return
    e.stopPropagation(); e.preventDefault()
    setDrag({ y0: e.clientY, g0: grant, val: grant })
    e.currentTarget.setPointerCapture(e.pointerId)
  }
  const move = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!drag) return
    // mobile audit §3.2: a 6px dead zone before the drag stages anything —
    // without it any press that drifted a pixel past a rounding boundary
    // committed a live reallocation on release
    if (Math.abs(e.clientY - drag.y0) < 6) return
    const dg = (drag.y0 - e.clientY) / (pxc * zoom)
    // ⚠ CLAMP AFTER ROUNDING, and round the FLOOR up. Rounding last put the
    // value back below its own floor whenever `min` (the committed amount)
    // was fractional — a sub-$1 seat under this node is enough — so with a
    // grant of 104.2 a small UPWARD drag produced 104: an increase gesture
    // that shrinks the grant. `Math.ceil(min)` is the smallest WHOLE grant
    // that still covers what the children hold, which is the real floor now
    // that a grant is a whole number (user ruling 2026-09-04).
    const v = Math.min(max ?? Infinity,
      Math.max(Math.ceil(min), Math.round(drag.g0 + dg)))
    if (draftMode) onDragValue?.(v)
    else {
      setDrag((d) => d && { ...d, val: v })
      // the ask card mirrors the offer in realtime (user report 2026-08-05);
      // canvas bars pass no onDragValue and are untouched
      onDragValue?.(v)
    }
  }
  const end = () => {
    if (!drag) return
    const v = drag.val
    setDrag(null)
    if (!draftMode && v !== grant) onCommit?.(v - grant)
    if (draftMode) onRelease?.()
  }
  /* a UA-initiated cancel (touch scroll arbitration, capture loss) must
     ABORT the drag — routing it through `end` committed a live reallocation
     from a gesture the browser itself abandoned (mobile audit §0 class;
     endNodeDrag got this fix 2026-08-01, this bar was missed) */
  const cancel = () => {
    if (!drag) return
    onDragValue?.(drag.g0)
    setDrag(null)
  }
  const delta = drag && !draftMode ? drag.val - drag.g0 : 0
  return (
    <div className={'cbar' + (draftMode || drag ? ' dragging' : '')}
      style={{
        height: len,
        background: creditBarBackground(pxc),
      }}
      onPointerDown={start} onPointerMove={move}
      onPointerUp={end} onPointerCancel={cancel}
      onWheel={(e) => e.stopPropagation()}>
      {/* while adjusting a non-top-level bar, a transparent ghost shows the
          ceiling the drag can reach (seat + grant + the parent's free) */}
      {(draftMode || drag) && maxGhost && Number.isFinite(max) &&
        <div className="cbar-max" style={{ height: Math.max(6, (seat + max!) * pxc) }} />}
      {/* inner layers live in a clip so they can never punch through the
          bar's rounded outline (border-box height overhang) */}
      <CreditBarPaint {...{seat, cur, committed, pxc, segments, draftMode}} />
      {/* F-05: the I-bar spanning current grant → offered grant */}
      {baseline != null && cur !== baseline && (
        <div className={'cbar-ibar' + (cur < baseline ? ' down' : '')}
          style={{ bottom: seatLen + Math.min(baseline, cur) * pxc,
                   height: Math.max(2, Math.abs(cur - baseline) * pxc) }} />
      )}
      <CreditBarStats {...{seat, cur, grant, committed, delta, draftMode, baseline}} />
    </div>
  )
}

export interface DraftNodeProps {
  pending?: boolean
  pos: Pt
  draft: DraftState
  map: Map<string, CanvasNode>
  seats: Record<string, number>
  maxTop: number
  defaultTop: number
  tree: TreePayload
  zoom: number
  pxc: number
  onConfirm: (name: string, grant: number, charter: string,
    scope: DraftScope | null) => void
  onCancel: () => void
  /** Changes only this local proposal; the final Hire submits the chosen tier. */
  onTierChange?: (tier: string) => void
  hires?: HireProviders
  /** told the pending grant whenever it changes (and on mount): the canvas
   *  keeps the org mailbox clear of this card's credit bar */
  onGrant?: (grant: number) => void
  /** Optional parent-owned fields let the canvas and Attention desk present
   *  the same in-progress hire without losing edits when the host changes. */
  form?: DraftForm
  onFormChange?: (update: (current: DraftForm) => DraftForm) => void
  /** The Attention desk presents this same form as a full-area editor. */
  attentionFill?: boolean
}

export type CharterPreset = {
  name: string; content: string; path: string
  chars?: number; truncated?: boolean
  source?: 'user' | 'bundled' | 'external'; dir?: string
}

export interface DraftForm {
  name: string
  charter: string
  scope: DraftScope | null
  chosen: CharterPreset[]
  grant: number
}

/** The label a preset is offered under. External template folders never
 *  shadow (user ruling 2026-09-23), so a name can repeat across the user
 *  folder, the bundled presets and any number of external folders; `path`
 *  identifies a choice and a repeated name is labelled with where it lives —
 *  its folder for an external template, its source otherwise — falling back
 *  to the full file path if even that repeats. A unique name stays bare. */
export function presetLabels(presets: CharterPreset[]): Map<string, string> {
  const count = (keys: string[]) => keys.reduce((m, k) => m.set(k, (m.get(k) ?? 0) + 1), new Map<string, number>())
  const names = count(presets.map(p => p.name))
  const where = (p: CharterPreset) => p.source === 'external' ? (p.dir ?? p.path) : (p.source ?? p.path)
  const first = presets.map(p => (names.get(p.name) ?? 0) > 1 ? `${p.name} — ${where(p)}` : p.name)
  const again = count(first)
  return new Map(presets.map((p, i) => [p.path,
    (again.get(first[i]!) ?? 0) > 1 ? `${p.name} — ${p.path}` : first[i]!]))
}

export function DraftNode({ pos, draft, map, seats, maxTop, defaultTop,
  tree, zoom, pxc, onConfirm, onCancel, onGrant, onTierChange, hires = {},
  form, onFormChange, attentionFill = false, pending = false }: DraftNodeProps) {
  const [localName, setLocalName] = useState('')
  const name = form?.name ?? localName
  const setName = (next: string | ((current: string) => string)) => {
    const value = typeof next === 'function' ? next(name) : next
    if (form) onFormChange?.(current => ({ ...current, name: value }))
    else setLocalName(value)
  }
  useEffect(() => { firstUseName(tree.slug, name) }, [tree.slug, name])
  const [localCharter, setLocalCharter] = useState('')
  const charter = form?.charter ?? localCharter
  const setCharter = (next: string | ((current: string) => string)) => {
    const value = typeof next === 'function' ? next(charter) : next
    if (form) onFormChange?.(current => ({ ...current, charter: value }))
    else setLocalCharter(value)
  }
  // pre-hire permissions (user spec): configure the agent's dirs, tool
  // switches, MCP grants and visibility BEFORE hiring — no post-hire
  // adjustment needed. null = the org/parent defaults, untouched.
  const [localScope, setLocalScope] = useState<DraftScope | null>(null)
  const scope = form ? form.scope : localScope
  const setScope = (next: DraftScope | null | ((current: DraftScope | null) => DraftScope | null)) => {
    if (form) onFormChange?.(current => ({ ...current,
      scope: typeof next === 'function' ? next(current.scope) : next }))
    else setLocalScope(next)
  }
  const [permsOpen, setPermsOpen] = useState(false)
  const [settingsTab, setSettingsTab] = useState<'charter' | 'model' | 'scope' | 'tools'>('charter')
  const [modelAnchor, setModelAnchor] = useState<HTMLElement | null>(null)
  const modelButton = useRef<HTMLButtonElement | null>(null)
  const closeModelPicker = () => {
    setModelAnchor(null)
    modelButton.current?.focus({preventScroll:true})
  }
  const chooseModel = (tier: string) => {
    if (tier === draft.tier) return
    // Folders, tools and visibility are independent of the model. Only discard
    // an account the new provider/model cannot use; map a known unsupported
    // effort just as the effort bar does, rather than submit an invalid hire.
    setScope(current => {
      if (!current) return current
      const next = { ...current }
      const offer = peekStaffingOptions(tree.slug)?.tiers.find(t => t.tier === tier)
      if (providerOf(tier) !== providerOf(draft.tier)
          || (next.account && offer && !offer.accounts.some(a => a.value === next.account || a.id === next.account))) {
        delete next.account
      }
      // a level picked for another model is never sent to the user's own server
      if (tier !== draft.tier && isLangServerTier(tier)) delete next.effort
      const levels = MUSE_TIERS.includes(tier)
        ? museEffortLevels(tier, null, next.account || null) : tierEffortLevels(tree.slug, tier)
      if (next.effort && levels && !levels.includes(next.effort)) {
        const ranked = EFFORT_LEVELS.filter(l => levels.includes(l))
        next.effort = ranked.filter(l => EFFORT_LEVELS.indexOf(l) <= EFFORT_LEVELS.indexOf(next.effort!)).at(-1)
          ?? ranked[0] ?? ''
      }
      delete next.model_version
      delete next.fast_mode
      if (tier !== 'luna') delete next.prefer_reserve
      return next
    })
    onTierChange?.(tier)
  }
  // named charter presets (user ruling): every .md in docs/charters/. Picked
  // presets appear as CARDS, not text (user spec) — click removes, hover
  // shows the source file's path on disk; only finalizing the hire turns
  // them into actual charter text (prepended to any manual entry).
  const [presets, setPresets] = useState<CharterPreset[]>([])
  const [localChosen, setLocalChosen] = useState<CharterPreset[]>([])
  const chosen = form?.chosen ?? localChosen
  const setChosen = (next: CharterPreset[] | ((current: CharterPreset[]) => CharterPreset[])) => {
    if (form) onFormChange?.(current => ({ ...current,
      chosen: typeof next === 'function' ? next(current.chosen) : next }))
    else setLocalChosen(next)
  }
  const [presetLoad, setPresetLoad] = useState<'pending' | 'error' | 'ready'>('pending')
  const [presetError, setPresetError] = useState<string | null>(null)
  const [presetRetry, setPresetRetry] = useState(0)
  useEffect(() => {
    let current = true
    setPresetLoad('pending')
    setPresetError(null)
    getCharters().then((r) => {
      if (!current) return
      setPresets(r.charters ?? [])
      setPresetLoad('ready')
    }).catch((e: unknown) => {
      if (!current) return
      setPresetError(e instanceof Error && e.message ? e.message : 'request failed')
      setPresetLoad('error')
    })
    return () => { current = false }
  }, [presetRetry])
  const labels = presetLabels(presets)
  const finalCharter = () =>
    [...chosen.map((c) => c.content), charter].filter((t) => t.trim())
      .join('\n\n')
  // ⚠ charter text used to be cut without a word — at 6000 on the way out of
  // /api/charters and at 4000 on the way in. Neither cut exists any more
  // (charters are uncapped; the preset bound is far above any real file), but
  // `cut` marks a preset the endpoint had to bound; the warning below explains
  // the resulting content without changing the hire flow.
  const cut = chosen.filter((c) => c.truncated)
  // top-level drafts pre-fill the org's default grant (50 unless configured)
  const [localGrant, setLocalGrant] = useState(() =>
    draftOpeningGrant(draft, defaultTop, map))
  const grant = form?.grant ?? localGrant
  const setGrant = (next: number | ((current: number) => number)) => {
    const value = typeof next === 'function' ? next(grant) : next
    if (form) onFormChange?.(current => ({ ...current, grant: value }))
    else setLocalGrant(value)
  }
  const grantCb = useRef(onGrant)
  grantCb.current = onGrant
  useEffect(() => { grantCb.current?.(grant) }, [grant])
  // Projects are placement only. Match the real agent funding chain and
  // reserve the new seat before offering grant headroom.
  const max = hireGrantMax(draft.parent, seats[draft.tier] ?? 0, map,
    {max_top_grant: maxTop, cascade_hire: tree?.cascade_hire},
    draft.above ? (map.get(draft.above.anchor)?.seat ?? 0) + (map.get(draft.above.anchor)?.grant ?? 0) : 0)
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => { if (!pending && e.key === 'Escape' && !e.defaultPrevented) onCancel() }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [onCancel, pending])
  useHireTierLimitWarnings()
  const ok = !pending && name.trim().length > 0
  // only a metered key can run the model and none is chosen: the button opens
  // the settings, where the Account row asks, instead of hiring
  const awaitsAccount = hireAwaitsAccount(tree?.slug ?? '', draft.tier, tree?.default_account, scope?.account)
  const limitWarn = draftAccountLimitWarning(tree?.slug ?? '', draft.tier, tree?.default_account, scope?.account)
  const hire = () => {
    if (!ok) return
    if (awaitsAccount) { setSettingsTab('model'); setPermsOpen(true); return }
    onConfirm(normalizeUserEnteredName(name), grant, finalCharter(), scope)
  }
  // a hire on its way (user 2026-10-20 16:45Z): the placeholder stays, greyed,
  // and takes no focus or clicks until the new card replaces it. React 18 has
  // no boolean `inert` prop (it warns and drops it), so the attribute is set
  // on the element, as the Attention desk's list does.
  const pendingRef = useRef<HTMLDivElement | null>(null)
  useLayoutEffect(() => { pendingRef.current?.toggleAttribute('inert', pending) }, [pending])
  // A draft already knows its tier, so it also knows its provider. Do not wait
  // for the hire to become a persisted TreeNode before applying provider
  // chrome: otherwise the dashed "uninitialized" Codex card briefly wears
  // Claude terracotta and flips to teal only after creation.
  const providerClass = ' prov-' + providerOf(draft.tier)
  return (
    <div ref={pendingRef} aria-busy={pending} className={'sq draft' + providerClass + (pending ? ' draft-pending' : '') + (attentionFill ? ' draft-attention-fill' : '')} style={attentionFill ? {
      transform: 'none', width: '100%', height: '100%', boxSizing: 'border-box', padding: 0,
    } : {
      transform: `translate(${pos.x}px, ${pos.y}px)`, width: NODE_W, height: NODE_H,
    }} onPointerDown={(e) => e.stopPropagation()}>
      <CreditBar seat={seats[draft.tier] ?? 0} grant={grant} committed={0}
        draftMode max={max}
        onDragValue={setGrant} zoom={zoom} pxc={pxc} />
      <div className="draft-tag">{pending ? 'hiring…' : 'uninitialized'}</div>
      {/* the form is authored at natural screen scale and counter-scaled into
          the card — the desk's inverted-scale regime, on a 200px surface so
          the whole hiring flow stays near overview zoom */}
      <div className="draft-over" onWheel={(e) => e.stopPropagation()}>
        <div className="draft-inner" style={attentionFill ? {
          width: '100%', height: '100%', transform: 'none', boxSizing: 'border-box', padding: 16,
        } : undefined}>
          {/* top row: tier token · name entry · gear — one flex row, all three
              the same height with equal gaps (user ruling); the gear is
              always visible and stages the pre-hire permissions */}
          <div className="df-head">
            <button ref={modelButton} type="button" className={'tier letter-chip df-model t-' + draft.tier + (limitWarn ? ' limit-warn' : '')}
              aria-label={`Change model (${tierLabel(draft.tier)})`} aria-haspopup="dialog" aria-expanded={!!modelAnchor}
              title={limitWarn ? `${tierLabel(draft.tier)} — change the model to hire (${limitWarn})` : `${tierLabel(draft.tier)} — change the model to hire`} disabled={pending || !onTierChange}
              onClick={e => modelAnchor ? closeModelPicker() : setModelAnchor(e.currentTarget)}>{TIER_LETTER[draft.tier]}</button>
            <input className="df-name" placeholder="name…" value={name} disabled={pending}
              // focus WITHOUT scroll: autoFocus on an element inside the
              // world transform made the browser scroll the overflow:hidden
              // viewport when the draft spawned off-screen (from a desk)
              ref={(el) => {
                if (el && !el.dataset.f) {
                  el.dataset.f = '1'
                  el.focus({ preventScroll: true })
                }
              }}
              onChange={(e) => setName(e.target.value)}
              onKeyDown={(e) => { if (e.key === 'Enter' && ok) hire() }} />
            <button className="df-gear" disabled={pending}
              title="Draft settings — applied with the hire"
              onClick={() => setPermsOpen(true)}>
              <SettingsIcon fontSize="inherit" /></button>
          </div>
          {/* grant lives ONLY on the credit bar (user ruling) — no slider,
              no readout line; the bar's own tip reports grant + seat */}
          {presetLoad === 'pending' && (
            <div className="df-preset-status" role="status" aria-live="polite">
              Loading charter presets...
            </div>
          )}
          {presetLoad === 'error' && (
            <div className="df-preset-status" role="alert">
              Unable to load charter presets ({presetError ?? 'request failed'}).
              <button type="button"
                onClick={() => setPresetRetry((n) => n + 1)}>Retry</button>
            </div>
          )}
          {/* a preset is identified by its file PATH, not its name: external
              template folders can offer the same name more than once */}
          {presetLoad === 'ready' && presets.length > 0 && (
            <select className="df-preset-add" value=""
              onChange={(e) => {
                const p = presets.find((x) => x.path === e.target.value)
                if (p && !chosen.some((c) => c.path === p.path)) {
                  setChosen((cs) => [...cs, p])
                  // user spec: the FIRST chosen preset names a still-unnamed
                  // agent after itself (typing over it still works)
                  if (!name.trim()) setName(p.name)
                }
              }}>
              <option value="">add charter preset…</option>
              {presets.filter((p) => !chosen.some((c) => c.path === p.path))
                .map((p) => <option key={p.path} value={p.path}
                  title={p.path}>{labels.get(p.path) ?? p.name}</option>)}
            </select>
          )}
          {/* the picked cards live INSIDE the charter box (user spec) — they
              visually ARE part of the charter, compiled to text at hire */}
          <div className="df-charter-wrap" style={attentionFill ? { flex: '1 1 auto', minHeight: 0 } : undefined}>
            {chosen.length > 0 && (
              <div className="preset-cards">
                {chosen.map((c) => (
                  <button key={c.path} className="preset-card"
                    title={c.path ? `${c.path}\n(click to remove)` : 'click to remove'}
                    onClick={() => setChosen((cs) => cs.filter((x) => x.path !== c.path))}>
                    {labels.get(c.path) ?? c.name} <CloseIcon fontSize="inherit" />
                  </button>
                ))}
              </div>
            )}
            <textarea className="df-charter"
              placeholder="charter (optional): standing role notes…"
              value={charter} onChange={(e) => setCharter(e.target.value)}
              style={attentionFill ? { flex: '1 1 auto', minHeight: 0 } : undefined}
              onKeyDown={(e) => { if (e.key === 'Enter' && !e.shiftKey && ok && !isMobile) { e.preventDefault(); hire() } }} />
          </div>
          {cut.length > 0 && (
            <div className="df-charter-warn" role="alert">
              ⚠ {cut.map((c) => {
                const supplied = unicodeLength(c.content)
                if (c.chars == null) {
                  return `${c.name}: using ${formatCount(supplied)} characters supplied; original length unavailable, so omitted amount is unknown`
                }
                const original = c.chars
                const omitted = Math.max(0, original - supplied)
                const originalUnit = original === 1 ? 'character' : 'characters'
                const omittedUnit = omitted === 1 ? 'character' : 'characters'
                return `${c.name}: using ${formatCount(supplied)} of ${formatCount(original)} ${originalUnit}; ${formatCount(omitted)} ${omittedUnit} omitted`
              }).join(' · ')}. The hire gets only the first part. Shorten the preset file.
            </div>
          )}
          {limitWarn && (
            <div className="df-limit-warn" role="note">
              ⚠ {limitWarn}
            </div>
          )}
          <div className="df-foot">
            <span className="spacer" />
            <button onClick={onCancel} disabled={pending}><CloseIcon fontSize="inherit" /> cancel</button>
            <button className="primary" disabled={!ok} onClick={hire}
              title={pending ? 'hiring: the new agent takes this place when it appears'
                : !ok ? 'give the agent a name first' : awaitsAccount ? chooseAccountText(draft.tier) : undefined}>
              {awaitsAccount ? <><SettingsIcon fontSize="inherit" /> choose account</> : <><CheckIcon fontSize="inherit" /> hire</>}</button>
          </div>
        </div>
      </div>
      {permsOpen && (
        <DraftScopeModal key={draft.tier} draft={draft} map={map} tree={tree} scope={scope}
          tab={settingsTab} onTab={setSettingsTab} name={name} onName={setName} charter={finalCharter()}
          onCharter={value => { setChosen([]); setCharter(value) }}
          grant={grant} onGrant={setGrant} maxGrant={max} seat={seats[draft.tier] ?? 0}
          hires={hires} onTierChange={onTierChange ? chooseModel : undefined}
          onSave={setScope}
          close={() => setPermsOpen(false)} />
      )}
      {modelAnchor && <PickerPopover anchor={modelAnchor} onClose={closeModelPicker} kind="model"
        className="draft-model-picker" label="Choose draft model" focusFirst>
        <SpawnChips onSpawn={tier => { closeModelPicker(); chooseModel(tier) }} seats={seats}
          soleHire selected={draft.tier} {...hires}/>
      </PickerPopover>}
    </div>
  )
}
interface NodeSquareProps {
  /** Org template defaults; manual Quick chat picks are read at menu-open time. */
  quickChatDefaults?: TreePayload['quick_chat']
  node: CanvasNode
  retiredCount?: number
  onRetired?: () => void
  /** subtree fold (subtreefold.ts): present exactly while this card has
   *  members; `collapsed` carries the hidden members' summary */
  fold?: FoldInfo
  onToggleFold?: () => void
  pos: Pt
  lod: 'mini' | 'norm'
  focused: boolean
  dragging: boolean
  isDrop: boolean
  /** a subscriber of the feed chip under the pointer or focused (feedchips.tsx): the drop ring's look, not a drop */
  lit?: boolean
  seats: Record<string, number>
  codexHire?: HireState | null
  antigravityHire?: HireState | null
  claudeHire?: HireState | null
  openrouterHire?: HireState | null
  langserverHire?: HireState | null
  museHire?: HireState | null
  /** D-199: route out of the no-harness state (opens the accounts panel). */
  onNoHarness?: () => void
  map?: Map<string, CanvasNode>
  /** ref to the live node map when `map` is omitted for unfocused cards so
   *  unrelated agent status updates do not invalidate memoized cards */
  mapRef?: { readonly current: Map<string, CanvasNode> }
  maxGrant?: number
  maxGhost?: boolean
  hasLiveTeam?: boolean
  op: OpFn
  slug: string
  toast: ToastFn
  pxc: number
  zoom: number
  onSpawn: (tier: string) => void
  /** F-03: hire a sibling to this side (absent on piles/crowds — see render) */
  onSpawnSide?: (tier: string, side: 'left' | 'right') => void
  /** FR-25: the top-edge chips — hire a new SUPERIOR spliced above this node */
  onSpawnTop?: (tier: string) => void
  onConfig: (keepOpen?: boolean) => void
  onInbox: (keepOpen?: boolean) => void
  onTeam?: (keepOpen?: boolean) => void
  onDocket?: (keepOpen?: boolean) => void
  /** the context menu's "Open team docket" — this agent's docket widened to
   *  its whole subtree. There is no button for it on the card: the ticket's
   *  RC1 ruling puts the view behind the context menu and nowhere else. */
  onTeamDocket?: (keepOpen?: boolean) => void
  onLineage: (keepOpen?: boolean) => void
  /** FR-03: open a presented document in the in-page reader */
  onOpenDoc?: (id: string) => void
  /** open this agent's presentations in the shell's scoped modal */
  onOpenAgentGallery?: (agentId: string, opts?: { team?: boolean; keepOpen?: boolean }) => void
  onRecenter?: () => void
  onJump?: (id: string) => void
  /** create a project node under this agent (docs/rust-engine/PROJECT-NODES.md) */
  onNewProject?: () => void
  /** the project hire token on an edge: under it (b), beside it (l/r) or
   *  above it, holding it (t) — user 2026-10-16 21:02Z */
  onNewProjectAt?: (edge: 'b' | 'l' | 'r' | 't') => void
  cascadeAlloc: boolean
  maxTop: number
  pile?: Pile
  compactAt?: number
  onMailLink: MailLinkFn
  onWorkLink: WorkLinkFn
  onDragStart: (e: React.PointerEvent<HTMLDivElement>, id: string) => void
  onDragMove: (e: React.PointerEvent<HTMLDivElement>, id: string) => void
  onDragEnd: (e: React.PointerEvent<HTMLDivElement>, id: string,
    node: CanvasNode, focused: boolean) => void
  onDragCancel: (e: React.PointerEvent<HTMLDivElement>, id: string) => void
  /** compact map tier (mobile wave §5.1): the card renders as a MAP marker —
   *  tier block, name, status, last-turn stamp — no desk, no chips, no drag.
   *  Taps are arbitrated by the viewport (the sheet opens there). */
  mapMode?: boolean
  /** A hidden Canvas world retains its camera/card but cannot own the desk. */
  deskEligible?: boolean
  /** D-125 ②: watchdogs hide from the compact map; the owner card carries
   *  their count as a dot instead */
  dogs?: number
  /** D-200: compact maps still need to expose that part of the count is a
   * finite one-shot dog, even though the individual satellites are hidden. */
  oneShotDogs?: number
  /** the project slots it holds: a filled amber "⬢ build #1" chip each
   *  (the approved slots mockup, user 2026-10-18) */
  slotHolds?: SlotLease[]
  /** FR-3: this desk is open as a pinned screen-space window (pins.tsx).
   *  The card wears a marker at every zoom. */
  pinned?: boolean
  /** FR-3: the desk header's pin button — absent hides it (mobile, and
   *  every desk that is not the canvas desk: switchboard panels, the sheet) */
  onPin?: () => void
  /** FR-3: raise, un-strand and flash the pinned window (the card menu's "Desk as a pinned window") */
  onShowPin?: () => void
  /** "Open desk" (modal) — the host opens the modal (tempdesk.tsx). Takes
   *  the id because the same handler serves this card and the Agents List row,
   *  and the two menus must offer the same entries. */
  onOpenTemporary?: (id: string) => void
  /** hide an explicitly revealed retired agent again (hide-retired setting) */
  onDismiss?: () => void
}

/**
 * A badge that is ALSO an action, gated to desk view.
 *
 * THE RULE (user 2026-09-12, uploads/image-80.png). Outside desk view a card
 * is a thing you aim at to OPEN a desk. Its badge row is a row of SIGNS -
 * lifecycle, provenance, pinned, queued switch, limit, route - and two of
 * them happened to be buttons: the layers/stack count and the freeze badge
 * that thaws the agent. Both cost the operator twice. They fired a
 * consequential action nobody aimed at, and because a control has to stop
 * its own pointerdown to survive the viewport's pointer capture, they also
 * SWALLOWED the press meant to focus the agent - which the user named as the
 * point of the ticket: "make it easier for the user to click anywhere on an
 * agent's surface and focus it from a distance".
 *
 * NOTHING IS LOST, AND THE DESK IS THE PRECEDENT. The open desk already
 * draws both of these correctly: its freeze chip is a plain span and the
 * release is a separate, labelled `thaw` button beside it, and its
 * lineage control is its own button (desk.tsx). This makes the card agree
 * with the desk instead of merging a status chip and an action into one.
 *
 * A SPAN, NOT A DISABLED BUTTON - the shape `PresentationCard` already uses
 * for the same job (canvas/docs.tsx): out here it is not an action at all,
 * so there is nothing to disable and nothing to announce as unavailable, it
 * takes no tab stop, and it holds no handler, so the press it used to
 * swallow reaches the card.
 *
 * WARNING - AND NOT `aria-hidden`, which is where this departs from the doc
 * chips. "Has presented a document" is carried by other controls; "this
 * agent is halted" is carried by nothing else on the card. Hiding it would
 * take the STATUS from a screen reader while leaving it for everyone else.
 * The inert form is an ordinary span beside `limit`, `queued` and `remote`,
 * which are plain spans already.
 *
 * WARNING - `deskView` IS THE RULE, NOT A SWITCH. Both call sites below sit
 * inside `.sq-badges`, which is not drawn in desk view at all, so today it
 * is false by construction and the inert branch is the only one a card
 * takes. It is written as the condition anyway so there is ONE place that
 * says when a badge may act, rather than two hand-inerted buttons that the
 * next badge action would not know to copy.
 * Behaviour is measured in tools/test-compact-card-actions.mjs.
 */
function ActionBadge({ deskView, className, title, onAct, children }: {
  deskView: boolean
  className: string
  title?: string
  onAct: () => void
  children: ReactNode
}) {
  if (!deskView) return <span className={className + ' inert'} title={title}>{children}</span>
  return <button className={className} title={title}
    onPointerDown={(e) => e.stopPropagation()}
    onClick={(e) => { e.stopPropagation(); onAct() }}>{children}</button>
}

/**
 * Far-zoom state icon for agent nodes at distant zoom (lod === 'mini').
 *
 * Renders the model token in a corner and one centered, enlarged
 * representation of the agent's authoritative state. The agent name and all
 * other secondary interior details remain omitted at this scale.
 */
export function FarZoomStateIcon({ node, hiddenWorking = false }: {
  node: CanvasNode
  /** subtree fold: a folded-away member is mid-turn — the collapsed node's
   *  far icon summarises it as Active, without masking the node's own
   *  halted/frozen/queued/errored state */
  hiddenWorking?: boolean
}) {
  const visual = deriveAgentVisualState(node)
  const farKind = hiddenWorking
    && (visual.farKind === 'idle' || visual.farKind === 'done' || visual.farKind === 'working')
    ? 'active' : visual.farKind
  let stateIcon: ReactNode
  switch (farKind) {
    case 'halted':
      stateIcon = <span className="sq-far-status halted" role="status">
        <StopIcon className="sq-far-icon halted" titleAccess="Halted" />
      </span>
      break
    case 'frozen':
      stateIcon = <FrozenIcon className="sq-far-icon frozen tray-frozen" titleAccess="Frozen" />
      break
    case 'active':
      stateIcon = (
        <AutorenewIcon
          className={`sq-far-icon active cc-spin prov-${providerOf(node.tier ?? '')}`}
          titleAccess="Active"
        />
      )
      break
    case 'queued':
      stateIcon = <div className="sq-far-icon queued waiting" role="img" aria-label="Queued" title="Queued" />
      break
    case 'compacting':
      stateIcon = <div className="sq-far-icon compacting" role="img" aria-label="Compacting" title="Compacting" />
      break
    case 'archived':
      stateIcon = <RetireIcon className="sq-far-icon archived" titleAccess={visual.label} />
      break
    case 'working':
      stateIcon = <div className="sq-far-icon working" role="img" aria-label="Working" title="Working" />
      break
    case 'blocked':
      stateIcon = <div className="sq-far-icon blocked" role="img" aria-label="Blocked" title="Blocked" />
      break
    case 'done':
      stateIcon = <div className="sq-far-icon done" role="img" aria-label="Done" title="Done" />
      break
    case 'errored':
      stateIcon = <WarnIcon className="sq-far-icon errored" titleAccess="Error" />
      break
    case 'idle':
    default:
      // An idle agent with a last error keeps the idle ring and carries the
      // shared error marker inside it - still ONE state icon - exactly as the
      // norm node says Idle beside the same marker (symmetry audit #24)
      stateIcon = <div className="sq-far-icon idle" role="img" aria-label="Idle" title="Idle">
        <ErrorDot error={node.last_error} />
      </div>
      break
  }
  return <>
    <span className="sq-far-tier">
      <span className="sq-far-scaler">
        <TierChip tier={node.tier} />
        <span className="sq-far-name" title={node.account ? `${node.id}: account ${node.account}` : node.id}>
          {node.id}
        </span>
      </span>
    </span>
    {stateIcon}
  </>
}

const EMPTY_NODE_MAP = new Map<string, CanvasNode>()

export const NodeSquare = memo(function NodeSquare({ node, pos, lod, focused: deskOpen, dragging, isDrop, lit, seats, codexHire, antigravityHire, claudeHire, openrouterHire, langserverHire, museHire, onNoHarness, map, mapRef, maxGrant, maxGhost: maxGhostProp, hasLiveTeam, op, slug, quickChatDefaults,
  toast, pxc, zoom, onSpawn, onSpawnSide, onSpawnTop, onConfig, onInbox, onTeam, onDocket, onTeamDocket, onLineage, onOpenDoc, onOpenAgentGallery,
  onRecenter, onJump, onNewProject, onNewProjectAt, cascadeAlloc, maxTop, pile, compactAt,
  onMailLink, onWorkLink, onDragStart, onDragMove, onDragEnd, onDragCancel,
  mapMode, deskEligible = true, dogs, oneShotDogs, slotHolds, pinned, onPin, onShowPin,
  onOpenTemporary,
  onDismiss, retiredCount = 0, onRetired, fold, onToggleFold }: NodeSquareProps) {
  const liveMap = () => map ?? mapRef?.current ?? EMPTY_NODE_MAP
  // `focused` below is the card's LAYOUT state — desk-sized, head hidden, no
  // drag — which a pinned placeholder shares with an open desk. Only the
  // DeskChat mount itself keys on `deskOpen`.
  const showShortcuts = useAgentShortcuts()
  const supportsFast = useFastMode(node.tier, node.scope?.model_version || undefined)
  // Active speed, never a queued preference: unknown running evidence is silent.
  const activeFast = supportsFast && (node.busy
    ? node.fast_mode_current === true : node.scope?.fast_mode === true)
  const focused = cardIsDeskLayout(!!deskOpen)
  // pile fronts zoom on a plain CENTER click (user spec) — track the
  // pointer-down point so a drag's trailing click doesn't re-zoom
  const downAt = useRef<Pt | null>(null)
  // retire from the CARD (user request 2026-08-17): the seat-freeing action
  // no longer requires zooming to the desk — same confirm + undo-toast flow,
  // same retire/dissolve split as the desk's cc-actions
  // re-render when an ask is submitted, so the `asking` glow drops at once
  useSubmittedAsks()
  useSeenMentions()
  const [asking, setAsking] = useState<RetireKind | null>(null)
  const liveKids = effectiveReports(node.children).some((c) => c.state === 'live')
  // NEAREST-EDGE chip gating (user ruling 2026-08-04): only the set at the
  // edge the cursor is closest to shows — bottom hires a report, left/right
  // hire a coworker, top (FR-25) inserts a superior. Tracked here from the
  // card's own pointer moves; normalized distances so the card's aspect
  // ratio doesn't bias the pick.
  const [edge, setEdge] = useState<'b' | 'l' | 'r' | 't'>('b')
  const [expandedHireEdge, setExpandedHireEdge] =
    useState<'b' | 'l' | 'r' | 't' | null>(null)
  const expandedHireEdgeRef = useRef<'b' | 'l' | 'r' | 't' | null>(null)
  expandedHireEdgeRef.current = expandedHireEdge
  // A cluster cannot remain floating over a card after the camera moves. This
  // also clears it when zooming back into the unchanged, direct-chip path.
  useEffect(() => { if (expandedHireEdgeRef.current !== null) setExpandedHireEdge(null) }, [zoom])
  // THE CARD'S CONTEXT MENU (contextmenu.tsx). Every entry is one of the
  // card's own controls — the same callbacks, the same eligibility tests, the
  // same ConfirmModal for retire/dissolve. The LIST of entries is no longer
  // written here: it lives in canvas/agentmenu.tsx, because the Agents List
  // row offers the very same menu (user request 2026-09-12) and a second
  // hand-written copy is exactly the drift that ticket was about. This side
  // passes the card's own handlers and the two facts the builder cannot see.
  const menu = useContextMenu()
  // the desk's NATIVE window, read at menu-open time (deskhosts.tsx): whether
  // this agent's desk is already popped out decides which of the two entries
  // the builder offers, and a card must not hold a store subscription for it
  const deskNow = useDeskActionsNow(slug)
  const menuEntries = (): MenuEntry[] => {
    const desk = deskNow(node)
    return agentMenuEntries(node, {
      onRetiredList: onRetired, retiredCount,
      onPortable: (kind, hasTeam) => openPortable({ kind, org: slug, node: node.id, project: node.kind === 'project', hasTeam }),
      onOpenDesk: onRecenter,
      onInbox: () => onInbox(true),
      onTeam: onTeam ? () => onTeam(true) : undefined,
      onScratchFolder: scratchFolderAction(slug, node.id, toast),
      onTeamScratchFolder: scratchFolderAction(slug, node.id, toast, 'team'),
      onDocket: onDocket ? () => onDocket(true) : undefined,
      onTeamDocket: onTeamDocket ? () => onTeamDocket(true) : undefined,
      onPresentations: onOpenAgentGallery
        ? () => onOpenAgentGallery(node.id, { keepOpen: true }) : undefined,
      // the team's presentations, as on the Agents List row (user 2026-10-17 22:47Z)
      onTeamPresentations: onOpenAgentGallery
        ? () => onOpenAgentGallery(node.id, { team: true, keepOpen: true }) : undefined,
      onLineage: () => onLineage(true),
      onSettings: () => onConfig(true),
      onToggleFold: fold && onToggleFold ? onToggleFold : undefined,
      foldCollapsed: fold?.collapsed,
      onToggleUserAudience: () => audienceAction(slug,
        (node.audiences_explicit ?? node.audiences_held)?.includes(USER) ? 'revoke' : 'grant', node.id, USER)
        .catch((e: Error) => toast([`error: ${e.message}`])),
      onPin,
      onShowPin,
      // The registry mounts an unopened desk without moving the canvas.
      onPopout: !isMobile && desk.valid ? desk.requestPopout : undefined,
      onShowWindow: desk.show,
      // No recenter here or in popout. This entry exists
      // because a glance must not move the camera or change the focused agent,
      // so it does not mount the desk by walking to it — the modal mounts its
      // own borrowing slot. Same gate as pin/popout: none of this on mobile.
      onOpenTemporary: !isMobile && onOpenTemporary
        ? () => onOpenTemporary(node.id) : undefined,
      onHalt: () => { void toggleAgentHalt(slug, node.id, node.halt?.phase, toast) },
      onHire: onSpawn,
      onRetireAsk: setAsking,
      onNewProject,
      onDismiss,
      onContinueOn: (account) => void continueFrozenOnAccount(slug, node.id, account, toast),
    }, { pinned, piled: !!pile, detached: desk.detached, chat: chatTargetFor(liveMap(), node),
      quickChatTier: readQuickChat(slug, quickChatDefaults).tier,
      claudeHire, codexHire, antigravityHire, openrouterHire, langserverHire, museHire })
  }
  const live = node.state === 'live'
  const trackEdge = (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.buttons !== 0 || !live || node.isBearerOf || node.bearer_state) return
    const r = e.currentTarget.getBoundingClientRect()
    if (!r.width || !r.height) return
    const x = (e.clientX - r.left) / r.width
    const y = (e.clientY - r.top) / r.height
    const d = Math.min(x, 1 - x, 1 - y, y)
    const next = d === 1 - y ? 'b' : d === y ? 't' : d === x ? 'l' : 'r'
    if (edge !== next) setExpandedHireEdge(null)
    setEdge((cur) => cur === next ? cur : next)
  }
  const cls = ['sq', node.state, focused ? 'desk' : lod, 'tier-' + node.tier,
               'edge-' + edge]
  // A plain press on every non-draft, unfocused agent card walks to that
  // agent's desk (endNodeDrag -> centerOn). Keep that affordance distinct from
  // the canvas pan cursor; the lifted class below still owns the cursor while
  // the same card is actually being rearranged.
  const zoomable = !focused && !mapMode && node.state !== 'draft'
  if (zoomable) cls.push('zoomable')
  // provider theming (user spec 2026-08-28): codex agents wear an
  // blue accent — desk border/shadow and busy ring — where claude
  // wears terracotta. Dormant until codex hire lands; keyed on the tier
  // family so it needs no new payload field.
  if (node.tier) cls.push('prov-' + providerOf(node.tier))
  if (live) cls.push(procHaloClass(node))
  if (node.busy) cls.push('busy')
  if (dragging) cls.push('lifted')
  if (isDrop) cls.push('drop')
  if (lit) cls.push('feed-lit')
  if (node.bearer_state) cls.push('bearer')
  if (node.limit_locked) cls.push('locked')
  if (node.frozen) cls.push('frozen')
  // the durable halt paints the card red (user spec 2026-09-13); the org
  // killswitch paints EVERY card via `.viewport.killswitched .sq` instead,
  // so no per-node class is needed for that scope
  if (live && node.halt) cls.push('halted')
  if (readOnlyAgent(node)) cls.push('ro-agent')
  // aura semantics reworked (user ruling 2026-08-04): the bright terracotta
  // glow now means ONE thing — this agent needs the user's attention (an open
  // ask). Holding a user audience is a capability, not an emergency: it wears
  // the same soft steel as any other audience.
  // …and it goes out ON THE CLICK that answers it (docket v3-agent-node-
  // keeps-its-attention-glow-for-a-whi): the tree keeps the ask open until a
  // paced tree read after the save, so the glow outlived the card by seconds.
  // The card leaves on the submit (asksubmitted.ts, point 31); so does this.
  // A NEW ask (another id) glows as usual, and a refused submit brings it back.
  if ((node.ask && (node.ask.status === 'open' || node.ask.status === 'pending')
      && !askHidden(slug, node.ask.id))
      || (live && hasUnseenUserMention(node, slug))) {
    cls.push('asking')
  }
  // subtree fold rollup (liaison spec 2026-11-01): a collapsed node wears
  // its hidden members' summary in the same styling — the busy ring while
  // any is mid-turn, the asking aura while any needs the user. Collapsing
  // never hides attention; the count sits on the fold badge itself.
  if (fold?.collapsed && fold.working && !node.busy) cls.push('busy')
  if (fold?.collapsed && fold.attention && !cls.includes('asking')) cls.push('asking')
  if (node.audiences_held?.length) cls.push('aud')
  if (pinned) cls.push('pinned')
  const toggleHireB = useCallback(() => setExpandedHireEdge((open) => open === 'b' ? null : 'b'), [])
  const toggleHireL = useCallback(() => setExpandedHireEdge((open) => open === 'l' ? null : 'l'), [])
  const toggleHireR = useCallback(() => setExpandedHireEdge((open) => open === 'r' ? null : 'r'), [])
  const toggleHireT = useCallback(() => setExpandedHireEdge((open) => open === 't' ? null : 't'), [])
  const onSpawnLeft = useCallback((t: string) => onSpawnSide?.(t, 'left'), [onSpawnSide])
  const onSpawnRight = useCallback((t: string) => onSpawnSide?.(t, 'right'), [onSpawnSide])
  const onProjectB = useMemo(() => onNewProjectAt ? () => onNewProjectAt('b') : undefined, [onNewProjectAt])
  const onProjectL = useMemo(() => onNewProjectAt ? () => onNewProjectAt('l') : undefined, [onNewProjectAt])
  const onProjectR = useMemo(() => onNewProjectAt ? () => onNewProjectAt('r') : undefined, [onNewProjectAt])
  const onProjectT = useMemo(() => onNewProjectAt ? () => onNewProjectAt('t') : undefined, [onNewProjectAt])
  const cardRef = useRef<HTMLDivElement>(null)
  const hoveredRef = useRef(false)
  const farEligible = lod === 'mini' && !focused && !mapMode
  // `nameHover` drives both the far-zoom plate (`lod === 'mini'`) and the
  // medium-zoom truncated-name `<CardName>` overlay (`lod === 'norm'`), so keep
  // it active for every unfocused non-map card (including across mini <-> norm
  // transitions under a stationary pointer).
  const hoverEligible = !focused && !mapMode
  const [nameHover, setNameHover] = useState(false)
  const [nameFocus, setNameFocus] = useState(false)
  const nameHoverRef = useRef(false); nameHoverRef.current = nameHover
  const nameFocusRef = useRef(false); nameFocusRef.current = nameFocus
  useEffect(() => {
    const nextHover = hoverEligible ? hoveredRef.current : false
    if (nameHoverRef.current !== nextHover) setNameHover(nextHover)
    if (!farEligible && nameFocusRef.current) setNameFocus(false)
  }, [hoverEligible, farEligible])
  // The menu is a React child of the card, and closing it removes the element
  // under the pointer (or the focus), so no pointerleave / blur ever arrives: drop both on close.
  // A pointer still over the card puts it back with its next move.
  const nameMenuOpen = menu.isOpen
  const nameMenuWas = useRef(false)
  useEffect(() => {
    const was = nameMenuWas.current
    nameMenuWas.current = nameMenuOpen
    if (nameMenuOpen || !was) return
    // recompute from the DOM, not blindly off: a pointer still over the card
    // (Escape) or focus restored onto it (keyboard) keeps its label. The
    // browser re-evaluates :hover a beat after the menu leaves, so ask twice.
    const settle = () => {
      const el = cardRef.current
      let over = false
      try { over = !!el?.matches(':hover') } catch { /* no :hover support */ }
      hoveredRef.current = over
      if (hoverEligible) setNameHover(over)
      if (farEligible) setNameFocus(!!el && el.contains(el.ownerDocument.activeElement))
    }
    settle()
    const t = setTimeout(settle, 120)
    return () => clearTimeout(t)
  }, [nameMenuOpen, hoverEligible, farEligible])
  // FAR-ZOOM NAME ABOVE EVERY CARD. At mini the hovered card is deliberately
  // painted UNDER its neighbours (styles.css `.sq.mini:hover { z-index: 0 }`, so
  // the hire token never steals a neighbour's press), and the name reveal lives
  // inside that card's stacking context, so a neighbour covered it. The label
  // is click-through, so a copy in the world layer, above every card, costs no
  // hit-testing; the in-card copy is hidden while it shows.
  const farWant = farEligible && (nameHover || nameFocus)
  const farReveal = useFarZoomReveal(farEligible, farWant)
  const farGhost = farReveal.visible
  // FR-23: the most recent completed turn (killed included — TurnStat.at is
  // written unconditionally at completion, unlike NodeStatus.at)
  const lastTurn = node.turns?.[node.turns.length - 1]
  // the card never changes size or place — the desk fades in over it (design
  // ruling). (Every real/bearer card carries the credit trio — only the eye
  // root omits it, and it never renders through NodeSquare — hence the `!`s.)
  const seat = node.seat!, grant = node.grant!, free = node.free!
  const style: React.CSSProperties = {
    transform: `translate(${pos.x}px, ${pos.y}px)`,
    width: NODE_W, height: NODE_H,
    zIndex: focused ? 5 : dragging ? 8 : undefined,
  }
  if (zoom != null && zoom > 0) {
    Object.assign(style, {
      '--invzf': Math.max(1 / Z_MAX, 1 / zoom).toFixed(3),
    })
  }
  if (node.account && node.account_tint_ordinal != null) {
    const family = providerOf(node.tier ?? '')
    const base = family === 'openai' ? THEMES.codex.accent
      : family === 'google' ? THEMES.antigravity.accent
      : family === 'openrouter' ? THEMES.openrouter.accent
      : family === 'langserver' ? THEMES.langserver.accent : THEMES.claude.accent
    // Only the provider channel varies; work/status colors remain independent.
    Object.assign(style, { '--provider-accent': accountTint(base, node.account_tint_ordinal) })
  }
  // compact MAP tier (mobile wave, D-123/D-125): the card is a locator, not a
  // work surface — the desk lives in the full-screen sheet. Tier block, name,
  // status, last-turn stamp (FR-23 stays glanceable), watchdog count-dot
  // (D-125 ②). NO pointer handlers: the viewport arbitrates taps (a finger
  // that lands on a card must still be able to pan), and drag is hidden at
  // compact by design (§6). The `asking` aura class rides `cls` unchanged.
  if (mapMode) {
    const stat = node.last_status
    return (
      <div data-copy-agent-name={node.id} {...agentTooltipProps(node.id)}
        className={cls.join(' ') + ' maplod'} style={style}>
        <div className="map-top">
          <span className={'tier letter-chip t-' + node.tier} {...agentTooltipProps(node.id, true)}>{TIER_LETTER[node.tier!] ?? '?'}</span>
          <MapModeIndicator node={node} />
          {(dogs ?? 0) > 0 && <span className={'map-dogs' + ((oneShotDogs ?? 0) > 0 ? ' oneshot' : '')}
            aria-label={`${dogs} watchdog${dogs === 1 ? '' : 's'}${(oneShotDogs ?? 0) > 0
              ? `, ${oneShotDogs} one-shot dog${oneShotDogs === 1 ? '' : 's'}` : ''}`}>
            ◉{dogs}{(oneShotDogs ?? 0) > 0 && <small>1×{oneShotDogs}</small>}
          </span>}
        </div>
        <span className="map-name" {...agentTooltipProps(node.id)}>{node.id}</span>
        {node.halt || isUsageFrozen(node) || deriveTurnState(node) !== 'idle' ? (
          <MapTurnAge node={node} turn={lastTurn} />
        ) : (
          <LastTurnAge turn={lastTurn} busy={node.busy} variant="map" />
        )}
        {node.pending_switch && <div className="sq-badges"><QueuedModelBadge node={node} /></div>}
      </div>
    )
  }
  return (
    <div ref={cardRef} data-first-use-agent={node.id} data-copy-agent-name={focused ? undefined : node.id}
      {...agentTooltipProps(focused ? undefined : node.id)}
      className={cls.join(' ') + (farGhost ? ' far-ghosted' : '')} style={style}
      onPointerDown={(e) => {
        if (handleTouchBridgePointerDown(e)) return
        downAt.current = { x: e.clientX, y: e.clientY }
        if (!focused) onDragStart(e, node.id)
      }}
      onFocus={(e) => { if (farEligible && e.currentTarget.contains(e.target as Node)) setNameFocus(true) }}
      onBlur={(e) => { if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setNameFocus(false) }}
      onPointerEnter={() => { hoveredRef.current = true; if (hoverEligible) setNameHover(true) }}
      onPointerMove={(e) => {
        if (e.buttons === 0) { hoveredRef.current = true; if (hoverEligible) setNameHover(true) }
        trackEdge(e); onDragMove(e, node.id)
      }}
      onPointerUp={(e) => onDragEnd(e, node.id, node, focused)}
      onPointerLeave={() => {
        hoveredRef.current = false
        setExpandedHireEdge(null)
        setNameHover(false)
      }}
      /* the card's context menu — NOT at desk zoom: the open desk is its own
         surface (chat text, mail rows, its own header controls), and a
         right-click on its content must keep the browser's or the row's menu */
      onContextMenu={(e) => { if (!focused) menu.open(e, menuEntries) }}
      /* a UA-initiated cancel (touch arbitration, capture loss) must ABORT
         the drag — the end path's no-drop branch commits a reorder POST, so
         routing cancel through it turned a browser gesture cancellation
         into a live org restructure (mobile audit §0; fixed 2026-08-01) */
      onPointerCancel={(e) => onDragCancel(e, node.id)}
      onClick={(e) => {
        // pile front: center click = zoom onto the focused retiree (user
        // spec); margin clicks (the stack) are handled by the layers behind
        if (!focused && !pile) return
        if ((e.target as Element).closest('button, input, textarea, select, a, label, [role="button"], [contenteditable="true"], .mailrow, .eff-pop, .askcard')) return
        if (window.getSelection()?.toString()) return
        const d = downAt.current
        if (!focused && d && Math.hypot(e.clientX - d.x, e.clientY - d.y) > 5) return
        onRecenter?.()
      }}>
      {live && !node.isBearerOf && lod !== 'mini' && (
        <CreditBar seat={seat} grant={grant} committed={grant - free}
          segments={creditSegments(node.children)}   /* unrecoverable still holds */
          min={grant - free}
          max={maxGrant ?? Math.floor(grantLimits(node, liveMap(), {max_top_grant: maxTop, cascade_alloc: cascadeAlloc}).max)}
          maxGhost={maxGhostProp ?? (cascadeAlloc === false && !isTopLevel(node, liveMap()))}
          onCommit={(delta) => op({ op: 'reallocate', node: node.id, delta })
            .then(() => toast(
              [`${node.id} grant ${delta > 0 ? '+' : ''}${fmtCredits(delta)}`],
              () => op({ op: 'reallocate', node: node.id, delta: -delta })
                .catch(() => {})))
            .catch(() => {})}
          zoom={zoom} pxc={pxc} />
      )}
      {!focused && lod === 'mini' && (<>
        <FarZoomStateIcon node={node} hiddenWorking={!!(fold?.collapsed && fold.working)} />
        {/* the fold chevron at far zoom: a small corner chip like the hire
            strips' edge-anchored tokens, not a hover row over the body —
            it stops its own press, so aiming anywhere else still focuses */}
        {fold && onToggleFold && <FoldStack id={node.id} fold={fold} onToggle={onToggleFold} />}
      </>)}
      {!focused && lod !== 'mini' && <CardFace>
      {/* the whole world-scaled head disappears at focus — the desk renders its
          own compact chrome inside the counter-scaled panel (a world-scaled name
          and tier chip blow up to poster size at desk zoom) */}
      {!focused && <div className="sq-head">
        {/* Zoomed-out cards have three deliberate rows: model/name, live
            state plus CLI/context status, and actions. Keeping the title and
            status groups separate prevents long names and status controls from
            stealing the context wheel's hit area. */}
        <div className="sq-title">
          <span className={'tier letter-chip t-' + node.tier} {...agentTooltipProps(node.id, true)}>{TIER_LETTER[node.tier!] ?? '?'}</span>
          <CardName text={node.id} hovered={nameHover} layoutKey={`${node.tier}/${node.pending_switch?.tier}`}
            {...agentTooltipProps(node.id)} />
        </div>
        <div className="sq-meta">
          <ContextWheel occ={node.occupancy} cw={node.context_window}
            est={node.occupancy_est} compactAt={compactAt} />
          <div className="sq-workstate">
            {node.dnd || node.halt || isUsageFrozen(node) || deriveTurnState(node) !== 'idle' ? (
              <AgentWorkstate node={node} turn={lastTurn} live={live} />
            ) : (
              <>
                <span className={'sq-idle ' + deriveAgentVisualState(node).normalClass} data-streamer-freeform=""
                  title={node.last_status?.summary ?? undefined}>
                  {deriveAgentVisualState(node).normalLabel}
                </span>
                <LastTurnAge turn={lastTurn} busy={node.busy} variant="inline" />
              </>
            )}
          </div>
          <ErrorDot error={node.last_error} />
        </div>
      </div>}
      {/* far-zoom mini cards are locators: the hover shortcuts scale UP
          with inverse zoom and would swallow the click that focuses the
          agent (their pointerdown stopPropagation starves the drag-end
          click→centerOn path), so at mini they are UNMOUNTED — no hit
          target at all — not merely faded (user report 2026-09-10) */}
      {showShortcuts && !focused && <div className="sq-actions">
        {onDocket && <button className="mailbtn docketbtn" aria-label={`Docket for ${node.id}`}
          title={`Docket for ${node.id}`}
          onPointerDown={e => e.stopPropagation()}
          onClick={e => { e.stopPropagation(); onDocket() }}>
          <DocketIcon fontSize="inherit" />
        </button>}
        <button className={'mailbtn' + ((node.mail_pending ?? 0) > 0 ? ' has' : '')}
          aria-label={`mailbox of ${node.id}`}
          title={(node.mail_pending ?? 0) > 0
            ? `${node.mail_pending} mail waiting — open the mailbox of ${node.id}`
            : `open the mailbox of ${node.id}`}
          onPointerDown={(e) => e.stopPropagation()}
          onClick={(e) => { e.stopPropagation(); onInbox() }}>
          <MailIcon fontSize="inherit" />{(node.mail_pending ?? 0) > 0 &&
            <span className={'count prov-' + providerOf(node.tier ?? '')}>{node.mail_pending}</span>}
        </button>
        {onPin && !pinned &&
          <button className="expandbtn" aria-label="Expand agent window"
            title="Expand agent window"
            onPointerDown={(e) => e.stopPropagation()}
            onClick={(e) => { e.stopPropagation(); onPin() }}>
            <FullscreenIcon fontSize="inherit" />
          </button>}
        {/* retire without the zoom-in (user request 2026-08-17): hover-revealed
            like the gear/mail, confirm-gated like the desk button. Wears the
            desk's retire/dissolve split so it is never a dead control. */}
        {live && !node.isBearerOf && !node.bearer_state &&
          <button className="retirebtn"
            title={liveKids
              ? `dissolve — retire ${node.id} and its whole suborganization, freeing ${fmtCredits((node.seat ?? 0) + (node.grant ?? 0))} credit(s)`
              : `retire — frees ${fmtCredits((node.seat ?? 0) + (node.grant ?? 0))} credit(s); context kept, rehire brings it back`}
            onPointerDown={(e) => e.stopPropagation()}
            onClick={(e) => {
              e.stopPropagation()
              setAsking(liveKids ? 'dissolve' : 'retire')
            }}><RetireIcon fontSize="inherit" /></button>}
        {onDismiss && (
          <button className="dismissbtn"
            aria-label={`Dismiss ${node.id}`}
            title="dismiss — hide this retired agent again"
            onPointerDown={(e) => e.stopPropagation()}
            onClick={(e) => {
              e.stopPropagation()
              onDismiss()
            }}><CloseIcon fontSize="inherit" /></button>
        )}
        <button className="gearbtn"
          aria-label={`settings for ${node.id}`}
          title={`settings for ${node.id}`}
          onPointerDown={(e) => e.stopPropagation()}
          onClick={(e) => { e.stopPropagation(); onConfig() }}><SettingsIcon fontSize="inherit" /></button>
        {onOpenAgentGallery && (node.documents?.length ?? 0) > 0 &&
          <button className="presentedbtn" aria-label={`presented documents for ${node.id}`}
            title={`open presented documents for ${node.id}`}
            onPointerDown={(e) => e.stopPropagation()}
            onClick={(e) => { e.stopPropagation(); onOpenAgentGallery(node.id) }}>
            <DocIcon fontSize="inherit" />
          </button>}
        {/* its team while it has a live report, as its desk's Team tab (user
            2026-10-20 09:25Z); last, so no shortcut before it moves */}
        {onTeam && (hasLiveTeam ?? (liveTeamCount(liveMap(), node.id) > 0)) &&
          <button className="mailbtn teambtn" aria-label={`team of ${node.id}`}
            title={`open the team of ${node.id}: its reports and everyone under them`}
            onPointerDown={(e) => e.stopPropagation()}
            onClick={(e) => { e.stopPropagation(); onTeam() }}>
            <TeamIcon fontSize="inherit" />
          </button>}
      </div>}
      {!focused && (
        <div className="sq-badges">
          {/* no seat/free badges — the credit bar carries all of that */}
          {/* the project slots it holds, in the chip row and not on the
              status row (user 2026-10-18 10:52Z); a waiting claim is its
              own satellite chip, so no dogs here */}
          <AgentSlotChips agent={node.id} leases={slotHolds ?? []} />
          {/* LIFECYCLE AND PROVENANCE ARE TWO FACTS AND GET TWO CHIPS (user
              report 2026-08-28: "it looks retired… the ui is too similar; it
              needs to look more like a normal agent"). These used to share one
              `badge dim`, with the bearer state STANDING IN for the lifecycle
              state whenever it existed: a live bearer's only chip read
              `knowledge`, in the same grey, in the same slot where every other
              card says `archived`. So a rehired bearer mid-turn was labelled
              as though `knowledge` were its state. Now the lifecycle chip
              appears on exactly the cards that are not live — bearer or not —
              and the bearer mark is its own quieter, outlined chip beside it.
              An archived bearer therefore still shows `archived`, and shows it
              first. */}
          {node.state !== 'live' &&
            <span className="badge dim">{node.state}</span>}
          {/* FR-3: its desk is open as a pinned window — say so at every
              zoom, so the card is not mistaken for one that will open */}
          {pinned && <span className="badge pinbadge" title="this desk is pinned as a window">pinned</span>}
          {node.bearer_state &&
            <span className="badge bearermark"
              title={`${node.bearer_state} bearer — where this agent's context `
                + 'came from, not what it is doing; a rehired bearer works '
                + 'like any other agent'}>{node.bearer_state}</span>}
          {/* ⭐ clickable (user ruling 2026-08-06): the freeze badge IS the
              per-node thaw — the control lives where the user finds the
              agent, not only in org-level panels */}
          {/* the per-node thaw (user ruling 2026-08-06) used to ride on
              this chip. Since 2026-09-12 the chip is a SIGN out here and the
              release is the desk's own `thaw` button - the title says what
              is wrong and no longer invites a click a zoomed-out card must
              not accept. See ActionBadge. */}
          {node.frozen &&
            <ActionBadge deskView={focused} className="badge frozen"
              title={[node.frozen.error,
                node.frozen.account
                  ? `account ${node.frozen.account}`
                    + (node.frozen.provenance === 'inferred'
                      ? ' (inferred from its pooled limit, not measured '
                        + 'for this tier)'
                      : '')
                  : null].filter(Boolean).join(' — ') || undefined}
              onAct={() => {
                unstickNode(slug, node.id)
                  .then((r) => toast([r.released?.length
                    ? `${node.id} thawed (${r.released.join(', ')})`
                    : (r.status ?? 'nothing to release'),
                    ...(r.warnings ?? [])]))
                  .catch((e2: Error) => toast([`error: ${e2.message}`]))
              }}><FrozenIcon fontSize="inherit" />{' '}
              {FREEZE_LABEL_SHORT[freezeKind(node.frozen, node.limit_locked) ?? 'limit']}
              {/* ⚠ not on a HALTED badge: a fable lock's clock can never fire,
                  so it carries no estimate for a provenance to qualify and
                  "halted (inferred)" would read as doubt about the halt
                  itself. Same guard as the desk badge in desk.tsx. */}
              {!node.limit_locked && node.frozen.provenance === 'inferred'
                ? ' (inferred)' : ''}</ActionBadge>}
          {activeFast && <span className="badge fast-mode" title="fast" aria-label="fast">
            <BoltIcon fontSize="inherit" />
          </span>}
          {node.remote_controlled &&
            <span className="badge frozen"
              title="the user is driving this session from another device — mail queues until release (gear panel)">
              remote</span>}
          {/* D-234 (user requirement 2026-09-03: "some flag somewhere visible
              on the agent that it will occur next turn"): a switch queued
              behind the running turn is WORN by the agent for as long as it
              waits — not only in the dialog at the moment of action. It names
              the target, and it clears with the field: applied, cancelled, or
              replaced (then it names the new target). */}
          {node.limit_locked && <span className="badge dim"><LockIcon fontSize="inherit" /> limit</span>}
          {/* item 12 (user spec 2026-09-04): the pool a luna is ACTUALLY on,
              on the card's second row as on the desk's — same component,
              same backend label, "last: " prefixed when it is not live */}
          <RouteBadge route={node.codex_route} />
          {/* WHICH ACCOUNT IS SERVING THIS TURN (user requirement
              2026-09-13), on the card's badge row as on the desk's — same
              component, same backend-composed field, so the two cannot
              disagree about what it says or when it appears.

              ⚠ ITS PLACE IN THIS BLOCK IS THE FAR-ZOOM EXCLUSION. The whole
              `.sq-badges` row is already gated on `lod !== 'mini'`, so the
              card is structurally absent at far zoom, where the node is a
              model token plus one large state icon and nothing else. It is likewise absent from
              the `mapMode` locator, which returns long before this. Both are
              asserted in usageaccountcard.test.tsx rather than left to the
              gate above happening to stay where it is. */}
          <ServingAccountBadge account={node.serving_account} />
          <QueuedAccountBadge node={node} />
          <QueuedModelBadge node={node} />
          <QueuedEffortBadge node={node} effortLevels={MUSE_TIERS.includes(node.tier ?? '')
            ? museEffortLevels(node.tier ?? '', node.scope?.model_version ?? null, node.account ?? null)
            : seatEffortLevels(slug, node.tier, node.scope?.model_version ?? null, seatHarness(node))}
            own={ownEffort(slug, node.tier, seatHarness(node))} />
          <QueuedFastBadge node={node} />
          {/* NON-DEFAULT THINKING EFFORT (docket
              `show-non-default-effort-level-on-agent-headers`), on the card's
              badge row as on the desk's — the SAME component, reading the same
              org default from context, so the two surfaces cannot disagree
              about the level, the wording, or when it appears at all. Absent
              whenever the agent has no effort of its own (shown even when it equals the org default), and
              absent as NOTHING rather than as an empty chip, so the row
              reserves no space for it. Its far-zoom and map exclusions are the
              ones this whole `.sq-badges` block already carries. */}
          <EffortLevelBadge node={node} effortLevels={MUSE_TIERS.includes(node.tier ?? '')
            ? museEffortLevels(node.tier ?? '', node.scope?.model_version ?? null, node.account ?? null)
            : seatEffortLevels(slug, node.tier, node.scope?.model_version ?? null, seatHarness(node))}
            own={ownEffort(slug, node.tier, seatHarness(node))} />
          <DndBadge active={node.dnd} nextTurn={node.dnd_next_turn} />
          <SessionZeroBadge node={node} />
          <SignInWaitBadge node={node} />
          <HarnessWaitBadge node={node} />
          {/* the subtree fold chevron, wearing the hidden count while
              folded — before the retired token, which stays last in both
              header rows (2026-10-21) */}
          {onRetired && <RetiredBadge parent={node.id} count={retiredCount} />}

        </div>
      )}
      </CardFace>}
      {/* the norm stack is the card's child, not the badge row's (a scaled, inset .card-face is a containing block) */}
      {!focused && lod !== 'mini' && fold && onToggleFold && <FoldStack id={node.id} fold={fold} onToggle={onToggleFold} />}
      {deskOpen && (
        <DeskChat node={node} map={liveMap()} op={op} slug={slug}
          eligible={deskEligible} openIn="card"
          toast={toast}
          onLineage={onLineage} onConfig={onConfig} compactAt={compactAt}
          onRecenter={onRecenter} onJump={onJump} maxTop={maxTop} pxc={pxc}
          onMailLink={onMailLink} onWorkLink={onWorkLink}
          onOpenDoc={onOpenDoc}
          onPin={onPin}
          onDismiss={onDismiss} />
      )}
      {/* user ruling: chips are NEVER disabled by the node's own free credits —
          a user hire §4.6-cascades, granting the chain whatever it lacks.

          ⚠ AND NOT GATED ON `lod` (user report 2026-09-11: the hire tokens
          "disappear at maximum zoom and only come back when the card quick
          actions do"). They shared the shortcut row's Z_MINI threshold from
          2026-09-10, because a far-zoom control can swallow the click that
          focuses an agent — but that is a claim about geometry, and the two
          controls do not share the geometry. `.sq-actions` is a card ROW,
          drawn over the body it would steal from; a hire strip is anchored
          1 world px inside an EDGE and grows outward, covering 0.24px of its
          own card at the zoom clamp, and `farCompact` already holds it to the
          card's own width. What it CAN reach is the neighbour it grows
          toward, and that is settled in the stylesheet by paint order rather
          than by hiding the control (`.sq.mini:hover`); the numbers and the
          hit tests are in tests/minihire_probe.py. */}
      {live && !node.isBearerOf && !node.bearer_state &&
        <SpawnChips onSpawn={onSpawn} seats={seats}
          codexHire={codexHire} antigravityHire={antigravityHire}
          claudeHire={claudeHire} onNoHarness={onNoHarness}
          openrouterHire={openrouterHire} langserverHire={langserverHire} museHire={museHire}
          zoom={focused ? undefined : zoom} expanded={expandedHireEdge === 'b'}
          onProject={onProjectB}
          onToggleExpanded={toggleHireB} />}
      {/* Presented markdown and HTML chips disappear at mini
          (user 2026-10-13). Unmount only this side attachment surface:
          documents remain in the tree and return at normal zoom; desks,
          pinned readers and the gallery keep their own presentation. */}
      {lod !== 'mini' && !focused && !pile && (node.documents?.length ?? 0) > 0 && onOpenDoc && (
        <DocChips slug={slug} docs={node.documents!} onOpen={onOpenDoc} />
      )}
      {/* F-03: side chips hire a COWORKER — same superior, landing on that
          side. Not on pile/crowd fronts: the card's edges there are the
          stack's layers, and "the side of the agent" is not a free position. */}
      {live && !node.isBearerOf && !node.bearer_state && !pile && onSpawnSide && (
        <>
          {/* transparent hover bridges (user report 2026-08-28). The columns
              now sit beyond the credit bar and the doc chips so they cannot
              cover them at any zoom — which puts a strip of empty canvas
              between card and chips, and the chips only exist while the card
              is hovered. Without these the chips would blink out as the cursor
              crossed that strip and the hire gesture would become the new
              unreachable thing. Pure hit area: no paint, under the bar and the
              doc chips, so they take nothing else's clicks. */}
          <div className="hsof-bridge bridge-l" aria-hidden="true" />
          <div className="hsof-bridge bridge-r" aria-hidden="true" />
          <SpawnChips side="left" onSpawn={onSpawnLeft}
            seats={seats}
            codexHire={codexHire} antigravityHire={antigravityHire}
            openrouterHire={openrouterHire} langserverHire={langserverHire} museHire={museHire}
            claudeHire={claudeHire} onNoHarness={onNoHarness}
            zoom={focused ? undefined : zoom} expanded={expandedHireEdge === 'l'}
            onProject={onProjectL}
            onToggleExpanded={toggleHireL} />
          <SpawnChips side="right" onSpawn={onSpawnRight}
            seats={seats}
            codexHire={codexHire} antigravityHire={antigravityHire}
            openrouterHire={openrouterHire} langserverHire={langserverHire} museHire={museHire}
            claudeHire={claudeHire} onNoHarness={onNoHarness}
            zoom={focused ? undefined : zoom} expanded={expandedHireEdge === 'r'}
            onProject={onProjectR}
            onToggleExpanded={toggleHireR} />
        </>
      )}
      {/* FR-25: top-edge chips SPLICE a new superior above this node — the
          draft takes this card's slot immediately (anchor hangs beneath it,
          dashed both ways), and the confirmed hire splices in server-side
          atomically. Same pile/bearer exclusions as the side chips. */}
      {live && !node.isBearerOf && !node.bearer_state && !pile && onSpawnTop && (
        <SpawnChips side="top" onSpawn={onSpawnTop}
          seats={seats}
          codexHire={codexHire} antigravityHire={antigravityHire}
          openrouterHire={openrouterHire} langserverHire={langserverHire} museHire={museHire}
          claudeHire={claudeHire} onNoHarness={onNoHarness}
          zoom={focused ? undefined : zoom} expanded={expandedHireEdge === 't'}
          onProject={onProjectT}
          onToggleExpanded={toggleHireT} />
      )}
      {/* portal to <body>: the card lives inside the world transform, where
          position:fixed would resolve against the scaled ancestor (same
          reason DraftScopeModal portals). The dialog itself — wording, op and
          undo toast, mirroring the desk's confirms verbatim — is
          AgentRetireConfirm, shared with the Agents List row's menu; only
          WHERE it is portaled is this card's own business. */}
      {menu.node}
      {asking && createPortal(
        <AgentRetireConfirm kind={asking} node={node} op={op} toast={toast}
          close={() => setAsking(null)} />, document.body)}
      <FarZoomName reveal={farReveal} cardRef={cardRef} pos={pos} name={node.id}
        icon={<TierChip tier={node.tier} />} />
    </div>
  )
})
