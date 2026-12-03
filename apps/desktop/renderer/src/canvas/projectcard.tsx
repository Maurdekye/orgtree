import { CardFace } from './cardface'
import { RetiredBadge } from './retiredbadge'
import { FoldStack } from './foldbadge'
import type { FoldInfo } from './subtreefold'
// canvas/projectcard.tsx — the canvas card of a PROJECT NODE
// (docs/rust-engine/PROJECT-NODES.md; user 2026-10-16): a node that stands
// for one project and is not an agent. It runs no turns and holds no
// credits, so it has no model, credit bar or turn state. Its mark is the
// folder, or the icon and theme colour its settings chose (projecttheme.tsx;
// USER 2026-10-28 m1c0bc6c121e9). Zoomed out it is a
// large folder; at middle zoom it shows its name, the activity chip (active /
// hired agents under it) and its documents (not its description: user
// 2026-10-18 08:50Z), with its shortcuts (docket, mailbox, presented, team,
// slots, listeners) only under "Show agent card shortcuts" and never over its
// open desk (user 2026-10-20 09:23Z–09:24Z). A click or zooming in walks
// to its PROJECT DESK (projectdesk.tsx; user 2026-10-17 19:38Z, 20:04Z), never
// a modal. It has an agent card's four hire strips, and its menu
// (projectMenuEntries, shared with the Agents List) reaches its mailbox,
// folder, presentations, settings, hires and nested projects, and its
// retirement. Agents and projects hang under it like under any card; dropping
// a card on it moves that card in.

import { memo, useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { audienceAction } from '../api'
import { createPortal } from 'react-dom'
import type { ToastFn, TreePayload } from '../types'
import { AutorenewIcon, DocIcon, DocketIcon, ListenersIcon, MailIcon, TeamIcon, ViewListIcon } from '../icons'
import { projectThemeFromNode } from '../projecttheme'
import { ProjectIconGlyph, ProjectMark } from './projecttheme'
import { NODE_H, NODE_W, useAgentShortcuts, USER, Z_MAX } from './shared'
import { SpawnChips } from './cards'
import type { CanvasNode, HireProviders, OpFn, Pt } from './shared'
import type { RefRoutes } from './reflinks'
import { ProjectActivity, ProjectDesk, projectDeskTabs, ProjectLastActivity } from './projectdesk'
import type { ProjectDeskTab } from './projectdesk'
import { DocChips } from './docs'
import { useContextMenu } from './contextmenu'
import { scratchFolderAction } from '../scratch-folder'
import { AgentRetireConfirm, projectMenuEntries } from './agentmenu'
import type { RetireKind } from './agentmenu'
import { slotsFull, heldSlotCount } from './slots'
import { projectHeaderFacts } from './projectheaderfacts'
import { listenersLive, mailQueueFolder } from './listeners'
import { readQuickChat } from '../quickchat'
import { agentTooltipProps } from './agentnav'
import { useAgentSurfaceRoutes } from './panelcorner'
import { FarZoomName, useFarZoomReveal } from './farzoomname'
import { CardName } from './cardname'
import { chatTargetFor } from '../mailboxpref'
import { handleTouchBridgePointerDown } from './touchhit'

export function isProject(node: Pick<CanvasNode, 'kind'> | null | undefined): boolean {
  return node?.kind === 'project'
}

interface ProjectSquareProps {
  node: CanvasNode
  retiredCount?: number
  onRetired?: () => void
  /** subtree fold (subtreefold.ts): present exactly while this project
   *  has members, as on an agent card */
  fold?: FoldInfo
  onToggleFold?: () => void
  pos: Pt
  lod: 'mini' | 'norm'
  /** the camera is on it: the card is its project desk (user 2026-10-17 19:38Z) */
  focused?: boolean
  /** its desk is pinned (the menu then offers Desk as a pinned window) */
  pinned?: boolean
  /** the menu's Focus: walk the camera to its desk */
  onFocus?: () => void
  onShowPin?: () => void
  /** what the desk reads: the tree (watchdogs, facts), the node map and the
   *  canvas's reference routes; without them a focused card stays a card */
  tree?: TreePayload
  map?: Map<string, CanvasNode>
  /** refs and precomputed facts when `tree`/`map` are omitted on unfocused
   *  cards so unrelated agent updates do not invalidate memoized cards */
  treeRef?: { readonly current: TreePayload }
  mapRef?: { readonly current: Map<string, CanvasNode> }
  headerFacts?: ReturnType<typeof projectHeaderFacts>
  deskTabs?: ProjectDeskTab[]
  refs?: RefRoutes
  onJump?: (id: string) => void
  onPin?: () => void
  dragging: boolean
  isDrop: boolean
  op: OpFn
  slug: string
  toast: ToastFn
  zoom: number
  /** which tiers a hire under it may use, as the agent menus offer them */
  hire: HireProviders
  seats: Record<string, number>
  onHire: (tier: string) => void
  /** "New project…" and its project token: a draft project card under it */
  onNewProject: () => void
  /** coworker and parent hires around the project, as around an agent (user
   *  2026-10-17 21:24:34Z): a sibling to a side, a superior spliced above */
  onSpawnSide?: (tier: string, side: 'left' | 'right') => void
  onSpawnTop?: (tier: string) => void
  /** the side and top strips' project tokens */
  onNewProjectAt?: (edge: 'l' | 'r' | 't') => void
  /** `folder` names the mailbox folder to land on (the queue badge: listeners while
   *  mail listeners are armed, else the inbox, as the desk's queue card opens it) */
  onInbox: (keepOpen?: boolean, folder?: string) => void
  onTeam?: (keepOpen?: boolean) => void
  onSettings?: (keepOpen?: boolean) => void
  /** the project's docket: its attached items */
  onDocket?: (keepOpen?: boolean) => void
  onOpenDoc?: (id: string) => void
  /** the project's presentations; `team` its team presentations (point 27) */
  onOpenGallery?: (id: string, opts?: { team?: boolean; keepOpen?: boolean }) => void
  /** its desk as a temporary modal, or popped out to a window (point 27) */
  onOpenTemporary?: () => void
  onPopout?: () => void
  /** hide it again when it was revealed under hide-retired (its desk's dismiss) */
  onDismiss?: () => void
  onDragStart: (e: React.PointerEvent<HTMLDivElement>, id: string) => void
  onDragMove: (e: React.PointerEvent<HTMLDivElement>, id: string) => void
  onDragEnd: (e: React.PointerEvent<HTMLDivElement>, id: string, node: CanvasNode, focused: boolean) => void
  onDragCancel: (e: React.PointerEvent<HTMLDivElement>, id: string) => void
}

export const ProjectSquare = memo(function ProjectSquare({ node, pos, lod, focused, pinned, onFocus, onShowPin, tree, map, treeRef, mapRef, headerFacts: headerFactsProp, deskTabs: deskTabsProp, refs, onJump, onPin, dragging, isDrop, op, slug, toast, zoom, hire, seats,
  onHire, onNewProject, onSpawnSide, onSpawnTop, onNewProjectAt, onInbox, onTeam, onSettings, onDocket, onOpenDoc, onOpenGallery,
  onOpenTemporary, onPopout, onDismiss, retiredCount = 0, onRetired, fold, onToggleFold, onDragStart, onDragMove, onDragEnd, onDragCancel }: ProjectSquareProps) {
  const menu = useContextMenu()
  const surfaceRoutes = useAgentSurfaceRoutes()
  // the mailbox hover button obeys "Show agent card shortcuts", like an
  // agent card's hover row (user 2026-10-17 19:37Z)
  const showShortcuts = useAgentShortcuts()
  const [asking, setAsking] = useState<RetireKind | null>(null)
  const [expandedHire, setExpandedHire] = useState<'b' | 'l' | 'r' | 't' | null>(null)
  // the nearest edge shows its strip, as on an agent card (NodeSquare.trackEdge)
  const [edge, setEdge] = useState<'b' | 'l' | 'r' | 't'>('b')
  const trackEdge = (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.buttons !== 0 || node.state !== 'live') return
    const r = e.currentTarget.getBoundingClientRect()
    if (!r.width || !r.height) return
    const x = (e.clientX - r.left) / r.width, y = (e.clientY - r.top) / r.height
    const d = Math.min(x, 1 - x, 1 - y, y)
    const next = d === 1 - y ? 'b' : d === y ? 't' : d === x ? 'l' : 'r'
    if (next !== edge) { setExpandedHire(null); setEdge(next) }
  }
  const toggleB = useCallback(() => setExpandedHire((v) => v === 'b' ? null : 'b'), [])
  const toggleL = useCallback(() => setExpandedHire((v) => v === 'l' ? null : 'l'), [])
  const toggleR = useCallback(() => setExpandedHire((v) => v === 'r' ? null : 'r'), [])
  const toggleT = useCallback(() => setExpandedHire((v) => v === 't' ? null : 't'), [])
  const onSpawnLeft = useCallback((t: string) => onSpawnSide?.(t, 'left'), [onSpawnSide])
  const onSpawnRight = useCallback((t: string) => onSpawnSide?.(t, 'right'), [onSpawnSide])
  const onProjectL = useMemo(() => onNewProjectAt ? () => onNewProjectAt('l') : undefined, [onNewProjectAt])
  const onProjectR = useMemo(() => onNewProjectAt ? () => onNewProjectAt('r') : undefined, [onNewProjectAt])
  const onProjectT = useMemo(() => onNewProjectAt ? () => onNewProjectAt('t') : undefined, [onNewProjectAt])
  const waiting = node.mail_pending ?? 0
  // its OWN presentations (point 27): the subtree's are its team presentations
  const docs = node.documents_count ?? node.documents?.length ?? 0
  // its slots at a glance, while it has a count: filled when full, outlined
  // with a slot free (the approved slots mockup, user 2026-10-18)
  const { slots, slotBadge, listenerBadges, queue } = headerFactsProp
    ?? projectHeaderFacts(node, tree, map ? listenersLive(map) : undefined)
  const slotTitle = `${heldSlotCount(slots)} of ${slots.total} concurrency slot${slots.total === 1 ? '' : 's'} held`
    + (slots.held.length ? ' by ' + slots.held.map((l) => l.agent).join(', ') : '')
    + (slots.line.length ? `; in line: ${slots.line.map((w) => w.agent).join(', ')}` : '')
  // the bottom edge's hire tokens only: agents and nested projects go under it
  const deskOpen = !!(focused && tree && refs && lod !== 'mini')
  // the shortcuts give way to the open desk, as an agent card's do (user 2026-10-20 09:23Z: they stayed
  // drawn, hover-revealed, over the desk)
  const shortcuts = showShortcuts && !deskOpen
  // Team, Slots and Listeners shortcuts exactly while the desk offers those
  // tabs (user 2026-10-20 09:24Z)
  const deskTabs: ProjectDeskTab[] = shortcuts ? (deskTabsProp ?? projectDeskTabs(node, map ?? new Map())) : []
  const cardRef = useRef<HTMLDivElement>(null)
  const hoveredRef = useRef(false)
  const [nameHover, setNameHover] = useState(false)
  const [nameFocus, setNameFocus] = useState(false)
  const nameHoverRef = useRef(false); nameHoverRef.current = nameHover
  const nameFocusRef = useRef(false); nameFocusRef.current = nameFocus
  const farEligible = lod === 'mini' && !focused
  const hoverEligible = !focused
  useEffect(() => {
    const nextHover = hoverEligible ? hoveredRef.current : false
    if (nameHoverRef.current !== nextHover) setNameHover(nextHover)
    if (!farEligible && nameFocusRef.current) setNameFocus(false)
  }, [hoverEligible, farEligible])
  const farReveal = useFarZoomReveal(farEligible, farEligible && (nameHover || nameFocus))
  // The card carries the same folder-then-name group as the floating plate, as
  // an agent card carries its own: hidden while the plate shows, it is the CSS
  // hover/focus reveal wherever the plate does not apply (USER 2026-10-26 "Never
  // hide on hover").
  const theme = projectThemeFromNode(node)
  const farIcon = <ProjectMark theme={theme} />
  // A portaled menu can disappear without pointerleave/blur. Reconcile the
  // card's real hover/focus, as agent cards do, so its label cannot get stuck.
  const menuWasOpen = useRef(false)
  useEffect(() => {
    const was = menuWasOpen.current
    menuWasOpen.current = menu.isOpen
    if (menu.isOpen || !was) return
    const settle = () => {
      const el = cardRef.current
      let over = false
      try { over = !!el?.matches(':hover') } catch { /* no :hover support */ }
      hoveredRef.current = over
      if (hoverEligible) setNameHover(over)
      if (farEligible) setNameFocus(!!el && el.contains(el.ownerDocument.activeElement))
    }
    settle()
    const timer = setTimeout(settle, 120)
    return () => clearTimeout(timer)
  }, [menu.isOpen, hoverEligible, farEligible])
  const cls = ['sq', 'project', node.state, deskOpen ? 'desk' : lod, 'edge-' + edge]
  // subtree fold rollup, the agent card's own classes (subtreefold.ts): a
  // collapsed project whose hidden member is mid-turn or needs the user
  // wears the busy ring / asking aura just as a collapsed agent does
  if (fold?.collapsed && fold.working) cls.push('busy')
  if (fold?.collapsed && fold.attention) cls.push('asking')
  if (pinned) cls.push('pinned')
  if (dragging) cls.push('lifted')
  if (isDrop) cls.push('drop')
  if (farReveal.visible) cls.push('far-ghosted')
  const style: React.CSSProperties = {
    transform: `translate(${pos.x}px, ${pos.y}px)`,
    width: NODE_W, height: NODE_H,
    zIndex: dragging ? 8 : undefined,
  }
  if (zoom > 0) Object.assign(style, { '--invzf': Math.max(1 / Z_MAX, 1 / zoom).toFixed(3) })
  // the theme colour colours the node itself (USER 2026-11-03 mc4fd305e1c09
  // "project nodes should be color-coded to their icons"), on the variable an
  // agent card's provider/account accent rides (cards.tsx NodeSquare), so the
  // same rules draw it; busy and asking keep their state colour (styles.css)
  if (theme?.color) Object.assign(style, { '--provider-accent': theme.color })
  const menuEntries = () => projectMenuEntries(node, {
    onRetiredList: onRetired, retiredCount,
    onInbox: () => onInbox(true),
    onTeam: onTeam ? () => onTeam(true) : undefined,
    onDocket: onDocket ? () => onDocket(true) : undefined,
    onSlots: surfaceRoutes ? () => surfaceRoutes.open('project-slots', node.id) : undefined,
    onListeners: surfaceRoutes ? () => surfaceRoutes.open('project-listeners', node.id) : undefined,
    onScratchFolder: scratchFolderAction(slug, node.id, toast, 'team'),
    onPresentations: onOpenGallery ? () => onOpenGallery(node.id, { keepOpen: true }) : undefined,
    onTeamPresentations: onOpenGallery ? () => onOpenGallery(node.id, { team: true, keepOpen: true }) : undefined,
    onOpenTemporary,
    onPopout,
    onSettings: () => onSettings?.(true),
    onToggleFold: fold && onToggleFold ? onToggleFold : undefined,
    foldCollapsed: fold?.collapsed,
    onToggleUserAudience: () => audienceAction(slug,
      (node.audiences_explicit ?? node.audiences_held)?.includes(USER) ? 'revoke' : 'grant', node.id, USER)
      .catch((e: Error) => toast(['error: ' + e.message])),
    onHire,
    onHireBeside: onSpawnSide ? (t) => onSpawnSide(t, 'right') : undefined,
    onHireAbove: onSpawnTop,
    onNewProject,
    onRetireAsk: setAsking,
    onDismiss,
    onOpenDesk: onFocus,
    onPin,
    onShowPin,
  }, { ...hire, pinned, quickChatTier: readQuickChat(slug, (tree ?? treeRef?.current)?.quick_chat).tier, chat: chatTargetFor(map ?? mapRef?.current ?? new Map(), node) })
  return (
    <div ref={cardRef} data-copy-agent-name={node.id}
      {...agentTooltipProps(deskOpen ? undefined : node.id)} className={cls.join(' ')} style={style}
      aria-label={`project ${node.id}`}
      onFocus={(e) => { if (farEligible && e.currentTarget.contains(e.target as Node)) setNameFocus(true) }}
      onBlur={(e) => { if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setNameFocus(false) }}
      onPointerEnter={() => { hoveredRef.current = true; if (hoverEligible) setNameHover(true) }}
      onPointerLeave={() => { hoveredRef.current = false; setExpandedHire(null); setNameHover(false) }}
      // a desk's own presses pan the canvas or work its controls, as an agent desk's do
      onPointerDown={(e) => {
        if (handleTouchBridgePointerDown(e)) return
        if (!deskOpen) onDragStart(e, node.id)
      }}
      onPointerMove={(e) => { if (e.buttons === 0) { hoveredRef.current = true; if (hoverEligible) setNameHover(true) } trackEdge(e); onDragMove(e, node.id) }}
      onPointerUp={(e) => onDragEnd(e, node.id, node, false)}
      onPointerCancel={(e) => onDragCancel(e, node.id)}
      onClick={(e) => {
        if (!deskOpen) return
        if ((e.target as Element).closest('button, input, textarea, select, a, label, [role="button"], [contenteditable="true"]')) return
        if (window.getSelection()?.toString()) return
        onFocus?.()
      }}
      onContextMenu={(e) => menu.open(e, menuEntries)}>
      {lod === 'mini' ? (<>
        {/* folded with a hidden member mid-turn, the centred glyph is the
            agent mini node's Active spinner (it wins over the theme); otherwise
            the project's themed icon, or the folder when unset — the far-tier
            name group below keeps the mark (subtree fold rollup) */}
        {fold?.collapsed && fold.working
          ? <span className="project-mini" {...agentTooltipProps(node.id)}><AutorenewIcon className="sq-far-icon active cc-spin" titleAccess="Active" /></span>
          : <span className="project-mini" style={theme?.color ? { color: theme.color } : undefined} {...agentTooltipProps(node.id)}><ProjectIconGlyph theme={theme} /></span>}
        {fold && onToggleFold && <FoldStack id={node.id} fold={fold} onToggle={onToggleFold} />}
        {farEligible && <span className="sq-far-tier" aria-hidden="true"><span className="sq-far-scaler">
          {farIcon}<span className="sq-far-name">{node.id}</span>
        </span></span>}
      </>) : (
        <CardFace fit={!deskOpen}>
          <div className="sq-head project-head">
            <div className="sq-title">
              <span className="project-mark" style={theme?.color ? { color: theme.color } : undefined} {...agentTooltipProps(node.id, true)}>
                <ProjectIconGlyph theme={theme} />
              </span>
              <CardName text={node.id} hovered={nameHover && !deskOpen} {...agentTooltipProps(node.id)} />
            </div>
            <div className="sq-meta project-meta">
              <ProjectActivity node={node} />
              <ProjectLastActivity node={node} />
              {node.state !== 'live' && <span className="badge dim">{node.state}</span>}
              {pinned && <span className="badge pinbadge"
                title="this desk is pinned as a window">pinned</span>}
            </div>
            <div className="sq-badges project-header-badges">
            {/* the desk header cards as buttons (audit #49): each badge opens the
                view its desk card opens, under the same routes and labels as the
                card's shortcuts; without the shell's routes it stays a fact */}
            {slotBadge && (surfaceRoutes ? <button type="button" className={'project-slots-badge' + (slotsFull(slots) ? ' full' : '')}
              aria-label={`slots of project ${node.id}`}
              title={slotTitle}
              onPointerDown={(e) => e.stopPropagation()}
              onClick={(e) => { e.stopPropagation(); surfaceRoutes.open('project-slots', node.id) }}>{slotBadge}</button>
              : <span className={'project-slots-badge' + (slotsFull(slots) ? ' full' : '')}
              title={slotTitle}>{slotBadge}</span>)}
            {listenerBadges.map((c) => surfaceRoutes ? <button type="button" key={c.key} className={'project-listeners-badge' + (c.bright ? ' bright' : '')}
              aria-label={`events of project ${node.id}`} title={c.title}
              onPointerDown={(e) => e.stopPropagation()}
              onClick={(e) => { e.stopPropagation(); surfaceRoutes.open('project-listeners', node.id) }}>{c.text}</button>
              : <span key={c.key} className={'project-listeners-badge' + (c.bright ? ' bright' : '')}
              title={c.title}>{c.text}</span>)}
            {queue && <button type="button" className={'project-queue-badge' + (queue.bright ? ' bright' : '')} title={queue.title}
              aria-label={`mailbox of project ${node.id}`}
              onPointerDown={(e) => e.stopPropagation()}
              onClick={(e) => { e.stopPropagation(); onInbox(true, mailQueueFolder(queue)) }}>{queue.text}</button>}
            {!deskOpen && onRetired && <RetiredBadge parent={node.id} count={retiredCount} />}

            </div>
          </div>
          {/* no description preview here: it lives on the project desk (user 2026-10-18 08:50Z) */}
          {shortcuts && <div className="sq-actions project-actions">
            {/* the agent card's hover row, for what a project holds (user
                2026-10-17 22:21Z): its docket, its mailbox with the waiting
                mail, and its own presented documents;
                then its team, slots and listeners (2026-10-20 09:24Z; no
                Summary, 09:24:35Z), each opening what its desk tab shows */}
            {onDocket && <button className="mailbtn docketbtn" aria-label={`Docket for project ${node.id}`}
              title={`Docket for project ${node.id}: the items owned by agents under it`}
              onPointerDown={(e) => e.stopPropagation()}
              onClick={(e) => { e.stopPropagation(); onDocket() }}>
              <DocketIcon fontSize="inherit" />
            </button>}
            <button className={'mailbtn' + (waiting > 0 ? ' has' : '')}
              aria-label={`mailbox of project ${node.id}`}
              title={waiting > 0
                ? `${waiting} mail waiting for a fair_queue watcher — open the project mailbox`
                : 'open the project mailbox'}
              onPointerDown={(e) => e.stopPropagation()}
              onClick={(e) => { e.stopPropagation(); onInbox() }}>
              <MailIcon fontSize="inherit" />{waiting > 0 && <span className="count">{waiting}</span>}
            </button>
            {/* always, as its desk tab: shown while it holds documents of its
                own, else revealed on hover like the mailbox */}
            {onOpenGallery &&
              <button className={docs > 0 ? 'presentedbtn' : 'mailbtn presentedbtn'}
                aria-label={`presented documents for project ${node.id}`}
                title={docs > 0 ? `open the ${docs} presented document${docs === 1 ? '' : 's'} of project ${node.id}`
                  : `open the presented documents of project ${node.id}`}
                onPointerDown={(e) => e.stopPropagation()}
                onClick={(e) => { e.stopPropagation(); onOpenGallery(node.id) }}>
                <DocIcon fontSize="inherit" />
              </button>}
            {onTeam && deskTabs.includes('team') &&
              <button className="mailbtn teambtn" aria-label={`team of project ${node.id}`}
                title={`open the team of project ${node.id}: the agents and projects under it`}
                onPointerDown={(e) => e.stopPropagation()}
                onClick={(e) => { e.stopPropagation(); onTeam() }}>
                <TeamIcon fontSize="inherit" />
              </button>}
            {surfaceRoutes && deskTabs.includes('slots') &&
              <button className="mailbtn slotsbtn" aria-label={`slots of project ${node.id}`}
                title={`open the concurrency slots of project ${node.id}`}
                onPointerDown={(e) => e.stopPropagation()}
                onClick={(e) => { e.stopPropagation(); surfaceRoutes.open('project-slots', node.id) }}>
                <ViewListIcon fontSize="inherit" />
              </button>}
            {surfaceRoutes && deskTabs.includes('listeners') &&
              <button className="mailbtn listenersbtn" aria-label={`events of project ${node.id}`}
                title={`open the events of project ${node.id}: the agents listening for its events`}
                onPointerDown={(e) => e.stopPropagation()}
                onClick={(e) => { e.stopPropagation(); surfaceRoutes.open('project-listeners', node.id) }}>
                <ListenersIcon fontSize="inherit" />
              </button>}
          </div>}
        </CardFace>
      )}
      {/* the norm stack is the CARD's child, not the badge row's: that row sits in a scaled, inset .card-face whose transform
          would become the stack's containing block (build-sol: it began 6px inside the card, 5.6px of 12 showing) */}
      {lod !== 'mini' && !deskOpen && fold && onToggleFold && <FoldStack id={node.id} fold={fold} onToggle={onToggleFold} />}
      {node.state === 'live' && (
        <SpawnChips onSpawn={onHire} seats={seats}
          claudeHire={hire.claudeHire} codexHire={hire.codexHire} antigravityHire={hire.antigravityHire}
          openrouterHire={hire.openrouterHire} langserverHire={hire.langserverHire} museHire={hire.museHire}
          zoom={zoom} expanded={expandedHire === 'b'} onToggleExpanded={toggleB}
          onProject={onNewProject} />
      )}
      {/* the agent card's transparent hover bridges (cards.tsx, styles.css .hsof-bridge): the coworker columns stand off
          the card and exist only while it is hovered, so without them they vanished as the pointer crossed the gap (USER
          2026-11-17 m75a0b53834c2, at mini zoom; norm too, USER 19:01:49Z mcbc35fe69dad). Not on the desk, which shows its
          chips without hover, so there is no gap to bridge. */}
      {node.state === 'live' && onSpawnSide && !deskOpen && <>
        <div className="hsof-bridge bridge-l" aria-hidden="true" />
        <div className="hsof-bridge bridge-r" aria-hidden="true" />
      </>}
      {node.state === 'live' && onSpawnSide && <>
        <SpawnChips side="left" onSpawn={onSpawnLeft} seats={seats}
          claudeHire={hire.claudeHire} codexHire={hire.codexHire} antigravityHire={hire.antigravityHire}
          openrouterHire={hire.openrouterHire} langserverHire={hire.langserverHire} museHire={hire.museHire}
          zoom={zoom} expanded={expandedHire === 'l'} onToggleExpanded={toggleL}
          onProject={onProjectL} />
        <SpawnChips side="right" onSpawn={onSpawnRight} seats={seats}
          claudeHire={hire.claudeHire} codexHire={hire.codexHire} antigravityHire={hire.antigravityHire}
          openrouterHire={hire.openrouterHire} langserverHire={hire.langserverHire} museHire={hire.museHire}
          zoom={zoom} expanded={expandedHire === 'r'} onToggleExpanded={toggleR}
          onProject={onProjectR} />
      </>}
      {node.state === 'live' && onSpawnTop && (
        <SpawnChips side="top" onSpawn={onSpawnTop} seats={seats}
          claudeHire={hire.claudeHire} codexHire={hire.codexHire} antigravityHire={hire.antigravityHire}
          openrouterHire={hire.openrouterHire} langserverHire={hire.langserverHire} museHire={hire.museHire}
          zoom={zoom} expanded={expandedHire === 't'} onToggleExpanded={toggleT}
          onProject={onProjectT} />
      )}
      {deskOpen && (
        <ProjectDesk node={node} slug={slug} tree={tree!} map={map ?? new Map()} toast={toast} refs={refs!}
          op={op} onJump={onJump} onConfig={onSettings} onPin={onPin} onPopout={onPopout} onOpenDoc={onOpenDoc}
          onDismiss={onDismiss} />
      )}
      {/* Own-only chips (user 2026-10-20 18:58Z), replacing the 2026-10-17 subtree rule. */}
      {lod !== 'mini' && !deskOpen && (node.documents?.length ?? 0) > 0 && onOpenDoc && (
        <DocChips slug={slug} docs={node.documents!} onOpen={onOpenDoc} />
      )}
      {menu.node}
      {asking && createPortal(
        <AgentRetireConfirm kind={asking} node={node} op={op} toast={toast}
          close={() => setAsking(null)} />, document.body)}
      <FarZoomName reveal={farReveal} cardRef={cardRef} pos={pos} name={node.id} icon={farIcon} />
    </div>
  )
})
