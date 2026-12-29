import { MentionLanding } from './mentionlanding'
// canvas/docket.tsx — the native work docket (docket-final-spec.md).
//
// SHAPED ON THE DOCUMENT GALLERY (same list-left/content-right structure,
// user spec) — wears the same `.settings.wide`/`.mailer`/`.mailer-list`/
// `.mailrow`/`.mailer-read` classes DocGalleryModal does, styled by its own
// `.docket-modal` scope the way `.gallery-modal` styles its own rows. The
// header follows the gallery's: the <h3> at the left and the filter checkboxes
// pushed to the RIGHT END, which is where the gallery's space-between layout
// puts its own — the grouping control sits on its own strip below so the header
// does not crowd.
//
// THREE GROUPINGS, ONE INVARIANT (user 2026-09-05): no group / by status / by
// agent. Whichever is chosen, the two filtered groups — backlog and archive —
// are APPENDED BELOW the current work, never mixed into it. Ticking a box adds
// a section at the end; it never re-sorts, reloads or resets what is already
// on screen, and never disturbs the selected item or a half-typed reply.
//
// Attached questions are NOT a second answering form: each is rendered as
// the real <AskCard> for the matching entry in `tree.asks` (which stays
// uncapped for every open ask), so answering here calls the exact same
// answerAsk/resolveBatch route the inbox/desk cards do. The item's own
// `questions` array (wire contract v3) is only used to know WHICH asks to
// look up and for the "who is asking" header — never to answer directly.

import { beginOpen, useOpenCommit } from '../opentiming'
import { useCheckWhenShort } from './loadmore'
import { memo, useCallback, useContext, useEffect, useId, useLayoutEffect, useMemo, useRef, useState } from 'react'
import { useDocketWindow } from './docketwindow'
import { usePanelSteps } from './panelsteps'
import { usePendingAttention } from '../pending-attention'
import { askSubmitted, useSubmittedAsks } from '../asksubmitted'
import { dismissAttention, flaggedNow, manualNow, useDismissedAttention } from '../attndismiss'
import type { ComponentProps, InputHTMLAttributes, KeyboardEvent as ReactKeyboardEvent, ReactNode, RefObject } from 'react'
import { PickField } from './pickfield'
import type {
  AskInfo, ToastFn, TreeNode, TreePayload, WorkActor, WorkItem, WorkItemsPayload, WorkReceipt,
} from '../types'
import {
  deleteWorkItemAttachment, getWorkReferences, getWorkItem,
  replyWorkItem, uploadWorkItemAttachment, workItemArtifactUrl,
  workItemAttachmentUrl,
  req, agentReferences,
} from '../api'
import { AttachIcon, CloseIcon, DocketIcon, DownloadIcon, TuneIcon } from '../icons'
import { agentNavProps, useAgentLinkChat, useAgentNavRegistry } from './agentnav'
import { objectTooltipProps } from './objecttooltip'
import { AttachThumb, fmtBytes, isImg } from './img'
import { AskCard } from './asks'
import { DocReader } from './docs'
import { revealDetachedDocument } from '../windowlife'
import { closeIfCentred, PinFrame } from './modalpin'
import { recordTicketSnapshot } from '../attract/ticketsnap'
import { lastReaderItem, openingWork, readerScope, rememberReaderItem, useReaderResume } from './readeropening'
import { AgentName, nodeTierOf } from './identity'
import { DocketSelection, DocketSelectionContext } from './docketselection'
import { MailReplyBox } from './mail'
import { sendLinkedReply } from '../events/reply'
import { replySentOnObject } from '../mailboxpref'
import { inlineMd, jumpKey, md } from './shared'
import { RefMdBody } from './refmd'
import type { MentionWorld } from './refmd'
import { ageTitle, ListAge } from './listage'
import { useWorkItems, useSelectedWork } from './useworkitems'
import { fmtAge, fmtFull } from '../timefmt'
import { buildMentionIndex } from './workrefs'
import type { MentionIndex } from './workrefs'
import { ForegroundViewContext, agentChat, openThreadRef, refToken, resolveRef, useAgentOutcome, useFeedRefs, useThreadRefs } from './reflinks'
import { openResolvedFeed } from './feedrefs'
import { DocketDescription } from './docketdesc'
import { useContextMenu } from './contextmenu'
import { useRowCopy } from './rowcopy'
import { quickStaffPath } from './quickstaff'
import { captureTicketMention, ticketMenuEntries, ticketStaffable, ticketStaffEntry } from './ticketmenu'
import { peekQuickStaff, prefetchQuickStaff, queueStaffingWarm } from './staffingoptions'
import type { QuickStaffPreview } from './quickstaff'
import type { MenuEntry } from './contextmenu'
import type { RefRoutes, RefWorld, ResolvedRef } from './reflinks'
import { openAppRef } from './apprefs'
import { useRefNames } from './refnames'
import type { RefKind, TypedRef } from './workrefs'
import { statusLabel } from './docketstatus'

// `review` is the AGENT check, not the user's (user ruling 2026-09-05)
const REVIEW_HELP ='Review by agents — a request for you rides the attention flag or a question'
// `blocked` names what it is stuck on and how the agent will hear of the
// answer or event; it is never nudged by the idle reminder (user 2026-09-07)
const BLOCKED_HELP = 'Cannot move until something outside the item happens — an answer, an event, another agent\'s work. It says what and how the agent will hear of it; it stays active and is never nudged by the idle reminder'
// the word on its own could be read as "finished with"; it means the opposite
// of Done, and the pane says which of the two ways it ended
const DROPPED_HELP = 'Ended WITHOUT being completed — cancelled, or failed in a way it cannot be recovered from. Closed and archived at once (no one-hour wait), but never Done'
// distinguishes it from both Blocked (stuck on something outside the item —
// this is not) and Done (not live yet — that is the whole reason it exists)
const DEPLOY_READY_HELP = 'Implementation is complete and awaiting deployment or publication. Active and actionable — not stuck on anything, and not yet live — so it stays on the desk and is nudged like any other in-flight status'
// the word "approved" on its own reads like "finished and signed off"; it means
// the opposite of Done, so the help says what is still owed and by whom
const APPROVED_HELP = 'A reviewer approved one exact commit and it is NOT on main yet — the item is still with its owner and the outstanding action is the landing. Completion happens after the push is recorded, never before it'
/** hover help, only where the status word can be read two ways */
const statusHelp = (status: string): string | undefined =>
  (status === 'review' ? REVIEW_HELP
    : status === 'blocked' ? BLOCKED_HELP
      : status === 'dropped' ? DROPPED_HELP
        : status === 'approved' ? APPROVED_HELP
          : status === 'deploy_ready' ? DEPLOY_READY_HELP : undefined)

/** Group-by-status order, exactly as specified: effective attention first,
 *  then blocked, in_progress, review, deploy_ready, open, done, then
 *  everything else that is closed. (`waiting` had its own group until the
 *  state was removed, user 2026-09-07; such rows now arrive as blocked.) A
 *  status the backend adds later lands in "Other" rather than vanishing —
 *  an unknown row must still be reachable. */
const STATUS_GROUPS: { key: string; heading: string }[] = [
  { key: 'attention', heading: 'Needs attention' },
  { key: 'blocked', heading: 'Blocked' },
  { key: 'in_progress', heading: 'In progress' },
  { key: 'review', heading: 'Agent review' },
  // between review and deploy-ready, which is where it sits in the real
  // sequence: reviewed, approved, not landed, then landed, then deployable
  { key: 'approved', heading: 'Approved — not landed' },
  { key: 'deploy_ready', heading: 'Deploy Ready' },
  { key: 'open', heading: 'Open' },
  { key: 'backlogged', heading: 'Backlogged' },
  { key: 'done', heading: 'Done' },
  { key: 'other', heading: 'Other closed' },
]

export type DocketGroupMode = 'none' | 'status' | 'agent'
const GROUP_MODES: { value: DocketGroupMode; label: string }[] = [
  { value: 'none', label: 'No group' },
  { value: 'status', label: 'Group by status' },
  { value: 'agent', label: 'Group by agent' },
]
/** app-local, per browser — a display preference, not org state */
const GROUP_KEY = 'orgtree.docket.group'

export function readGroupMode(): DocketGroupMode {
  try {
    const v = window.localStorage.getItem(GROUP_KEY)
    if (v === 'none' || v === 'status' || v === 'agent') return v
  } catch { /* storage disabled or unavailable — fall back to the default */ }
  return 'none'
}

function writeGroupMode(m: DocketGroupMode): void {
  try { window.localStorage.setItem(GROUP_KEY, m) } catch { /* ignore */ }
}

// THE ROW ORDER IS THE SERVER'S, and this file deliberately does not restate
// it. `ledger.work_list` already sorts every group by newest docket update
// first with the item id breaking a tie, which makes the order total and
// therefore stable across polls. Grouping here only PARTITIONS that sequence —
// `filter` and first-appearance bucketing both preserve relative order — so a
// group can never contradict the order the server chose, and there is no
// second copy of the comparator to drift out of step with it.
//
// ⚠ THE SORT SELECTOR DOES NOT WEAKEN THAT. `Updated` — the default, and what
// the docket has always shown — RETURNS THE SERVER'S ARRAY UNTOUCHED: there is
// still no client comparator on that path, so it cannot disagree with the
// server about anything. The two new orders are questions the server does not
// answer, so `sortItems` answers them here, with the SAME tie-break rule the
// server uses (the readable name, descending) — because the failure this
// prevents is not a wrong order, it is two rows trading places between two
// five-second polls while the reader's cursor is on one of them.

export type DocketSortMode = 'updated' | 'created' | 'status'
const SORT_MODES: { value: DocketSortMode; label: string; why: string }[] = [
  { value: 'updated', label: 'Last updated', why: 'most recently updated first' },
  { value: 'created', label: 'Newest first', why: 'most recently created first' },
  { value: 'status', label: 'Status changed', why: 'most recent status change first' },
]
const SORT_KEY = 'orgtree.docket.sort'

export function readSortMode(): DocketSortMode {
  try {
    const v = window.localStorage.getItem(SORT_KEY)
    if (v === 'updated' || v === 'created' || v === 'status') return v
  } catch { /* storage disabled or unavailable — fall back to the default */ }
  return 'updated'
}

function writeSortMode(m: DocketSortMode): void {
  try { window.localStorage.setItem(SORT_KEY, m) } catch { /* ignore */ }
}

/** The clock each mode reads.
 *
 *  ⚠ `status_at` IS SERVED FOR EVERY ITEM, including ones written before the
 *  field existed — the server derives those from retained history and falls
 *  back to their creation, never to a clock that moves for edits. So the
 *  fallback chain here is for a payload from an OLDER BACKEND, not for an
 *  older item, and it deliberately ends at `at`: falling through to
 *  `updated_at` would let a retitle read as a state change, which is the
 *  exact lie the durable field was added to remove. */
function sortStamp(it: WorkItem, mode: DocketSortMode): string {
  if (mode === 'created') return String(it.at ?? '')
  if (mode === 'status') return String(it.status_at ?? it.at ?? '')
  return String(it.docket_at ?? it.updated_at ?? '')
}

/** The row's AGE reads the SAME clock the list is sorted by (user 2026-09-07:
 *  "Newest first tickets show time since creation; Last status change shows
 *  time since the last status update"). One stamp, one function — `sortStamp`
 *  — so the order and the number beside each row can never disagree, and a
 *  progress note or a retitle cannot refresh a status age because the status
 *  clock is the durable `status_at` and nothing else. The tooltip names the
 *  clock and the full instant, so the bare "3h" is never ambiguous. The age
 *  is every list's (USER 2026-10-29 m019c9500d23a "A7 use time ago in list":
 *  canvas/listage.tsx), on one scale past hours. */
const AGE_CLOCK: Record<DocketSortMode, string> = {
  updated: 'updated', created: 'created', status: 'last status change',
}
export function rowAge(it: WorkItem, mode: DocketSortMode): { at: string; clock: string; text: string; title: string } {
  const at = sortStamp(it, mode) || String(it.at ?? '')
  return { at, clock: AGE_CLOCK[mode], text: fmtAge(at), title: ageTitle(at, AGE_CLOCK[mode]) }
}

/** One section's items in the chosen order, newest first.
 *
 *  ⚠ `updated` RETURNS THE INPUT ARRAY ITSELF. Not a copy, not a re-sort of an
 *  already-sorted list: the server's order IS this mode, and re-deriving it
 *  here would be a second comparator that agrees today and drifts later.
 *  ⚠ AND THE OTHERS ARE TOTAL. Same tie-break as `ledger.work_list` — the
 *  readable name, descending — so equal stamps cannot shuffle between polls. */
export function sortItems(items: WorkItem[], mode: DocketSortMode): WorkItem[] {
  if (mode === 'updated') return items
  return [...items].sort((a, b) => {
    const sa = sortStamp(a, mode)
    const sb = sortStamp(b, mode)
    if (sa !== sb) return sa < sb ? 1 : -1
    const na = String(a.slug ?? '')
    const nb = String(b.slug ?? '')
    return na < nb ? 1 : na > nb ? -1 : 0
  })
}

/** What we may honestly say about the agent an item points at. A node keeps
 *  its identity across session generations: when the node is live, the
 *  docket's name resolves to that live successor and its current model. Only
 *  a node that is actually retired gets the historical treatment. */
export type ActorFit = 'current' | 'retired' | 'gone' | 'unknown'

/** `unresolved` marks an agent a partial tree omitted whose exact lookup has
 *  not answered (or failed): not proven present and never proven gone. */
export interface NodeFacts { tier: string; generation: number; live: boolean; unresolved?: boolean }

export function buildNodeFacts(roots?: TreeNode[]): Map<string, NodeFacts> {
  const map = new Map<string, NodeFacts>()
  const walk = (nodes?: TreeNode[]) => {
    for (const n of nodes ?? []) {
      if (n.id) {
        map.set(n.id, {
          tier: nodeTierOf(n) ?? n.tier,
          generation: Number(n.generation ?? 0),
          live: n.state === 'live',
        })
      }
      walk(n.children)
    }
  }
  walk(roots)
  return map
}

const PROSE_TOKEN = /[A-Za-z0-9](?:[A-Za-z0-9_-]*[A-Za-z0-9])?/g
const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i
/** Tokens that are never worth an agent lookup: plain numbers, pieces of a
 *  timestamp (`2026-09-27T22`, `124Z`) and UUIDs. Word-shaped tokens stay:
 *  whether one names an agent is the backend's answer, not a guess here. */
export function notAgentShaped(id: string): boolean {
  return /^\d+$/.test(id) || /^\d[\d-]*(?:T\d+)?Z?$/i.test(id) || UUID.test(id)
}

/** Name-shaped words in an item's text, excluding what the caller already
 *  resolves. Bounded by count and by characters scanned: a candidate list,
 *  never an index of history. */
export function proseCandidates(value: unknown, skip: (id: string) => boolean,
                                cap = 256, chars = 200_000): string[] {
  const out = new Set<string>()
  let budget = chars
  const visit = (v: unknown, depth: number) => {
    if (out.size >= cap || budget <= 0 || depth > 6) return
    if (typeof v === 'string') {
      const text = v.slice(0, budget)
      budget -= text.length
      for (const m of text.matchAll(PROSE_TOKEN)) {
        const id = m[0]
        if (id.length >= 2 && id.length <= 64 && !notAgentShaped(id) && !skip(id)) out.add(id)
        if (out.size >= cap) return
      }
    } else if (Array.isArray(v)) v.forEach(x => visit(x, depth + 1))
    else if (v && typeof v === 'object') Object.values(v).forEach(x => visit(x, depth + 1))
  }
  visit(value, 0)
  return [...out].sort()
}

/** A bare agent name in an item's prose is a mention only when the agent
 *  resolves. On a SELECTED tree a retired agent may be omitted, so the
 *  name-shaped words are looked up in bounded batches for the tree's
 *  catalog; found agents join the index, and an item of the same name keeps
 *  winning the collision. A complete tree's index is returned unchanged. */
export function useProseAgentIndex(slug: string, source: unknown, index: MentionIndex): MentionIndex {
  const view = useContext(ForegroundViewContext)
  const catalog = view?.catalog_revision
  const candidates = useMemo(() => catalog === undefined ? []
    : proseCandidates(source, id => index.has(id) || !!view?.missing.includes(id)),
  [catalog, source, index, view])
  const key = JSON.stringify(candidates)
  const [answered, setAnswered] = useState(0)
  useEffect(() => agentReferences.subscribe(() => setAnswered(n => n + 1)), [])
  useEffect(() => {
    if (catalog !== undefined && candidates.length) agentReferences.request(slug, catalog, candidates)
  }, [slug, catalog, key])   // eslint-disable-line react-hooks/exhaustive-deps
  return useMemo(() => {
    if (catalog === undefined || !candidates.length) return index
    let out: MentionIndex | null = null
    for (const id of candidates) {
      const state = agentReferences.get(slug, catalog, id)
      if (state && 'ref' in state && state.ref && !index.has(id)) {
        out ??= new Map(index)
        out.set(id, { kind: 'agent', id, tier: state.ref.tier })
      }
    }
    return out ?? index
  }, [slug, catalog, key, index, answered])   // eslint-disable-line react-hooks/exhaustive-deps
}

/** Every agent an item names. Only these are looked up when omitted. */
export function itemActorIds(items: Iterable<WorkItem> | null | undefined): string[] {
  const ids = new Set<string>()
  const add = (a: unknown) => {
    if (a && typeof a === 'object' && typeof (a as WorkActor).node === 'string') ids.add((a as WorkActor).node)
  }
  for (const it of items ?? []) { add(it.owner); add(it.reviewer); add(it.last_updater); add(it.created_by) }
  return [...ids].sort()
}

/** Tree facts, completed for a SELECTED tree: an agent it does not carry is
 *  resolved by exact lookup for that tree's catalog. Until the answer lands it
 *  is `unresolved`; only the backend's `missing` makes it absent. A complete
 *  legacy tree is authoritative as it stands and asks nothing. */
export function useNodeFacts(slug: string, tree: TreePayload | null | undefined,
                             ids: readonly string[]): Map<string, NodeFacts> {
  const base = useMemo(() => buildNodeFacts(tree?.roots), [tree?.roots])
  const catalog = tree?.foreground?.catalog_revision
  const known = tree?.foreground?.missing
  const wanted = useMemo(() => catalog === undefined ? []
    : ids.filter(id => !base.has(id) && !known?.includes(id)), [catalog, base, known, ids])
  const wantedKey = JSON.stringify(wanted)
  const [answered, setAnswered] = useState(0)
  useEffect(() => agentReferences.subscribe(() => setAnswered(n => n + 1)), [])
  useEffect(() => {
    if (catalog !== undefined && wanted.length) agentReferences.request(slug, catalog, wanted)
  }, [slug, catalog, wantedKey])   // eslint-disable-line react-hooks/exhaustive-deps
  return useMemo(() => {
    if (catalog === undefined || !wanted.length) return base
    const facts = new Map(base)
    for (const id of wanted) {
      const state = agentReferences.get(slug, catalog, id)
      if (!state || !('ref' in state)) facts.set(id, { tier: '', generation: 0, live: false, unresolved: true })
      else if (state.ref) facts.set(id, { tier: state.ref.tier ?? '', generation: state.ref.generation ?? 0,
        live: state.ref.state === 'live' })
    }
    return facts
  }, [slug, catalog, base, wanted, answered])
}

export function actorFit(actor: WorkActor | null | undefined,
                         facts: Map<string, NodeFacts>):
  { fit: ActorFit; tier?: string } {
  if (!actor?.node) return { fit: 'gone' }
  const n = facts.get(actor.node)
  if (!n) return { fit: 'gone' }
  if (n.unresolved) return { fit: 'unknown' }
  // The actor's generation records who wrote the item, but it does not turn
  // the node id into a different identity. A live node is therefore the
  // current destination even when the item names an archived predecessor.
  if (!n.live) return { fit: 'retired', tier: n.tier }
  return { fit: 'current', tier: n.tier }
}

const FIT_WHY: Record<ActorFit, string | null> = {
  current: null,
  // a RETIRED agent keeps its recorded model, so the chip stays and the row
  // explains itself
  retired: 'this agent has been retired',
  gone: 'this agent is no longer in the org',
  unknown: "this agent's current status has not been confirmed yet",
}

/** An agent identity as it appears everywhere in this panel: the model chip
 *  only when we can honestly attribute it, the name truncating with a real
 *  ellipsis, and a jump to its desk. */
function ActorName({ actor, facts, onFocusAgent, close, availability }: {
  actor: WorkActor | null | undefined
  facts: Map<string, NodeFacts>
  onFocusAgent?: (agentId: string) => void
  close?: () => void
  availability?: 'live' | 'retired' | 'missing'
}) {
  if (!actor?.node) return null
  const identity = actorFit(actor, facts)
  const tier = identity.tier
  const fit = availability === 'live' ? 'current'
    : availability === 'missing' ? 'gone' : availability ?? identity.fit
  const why = FIT_WHY[fit]
  // ⚠ `why` STAYS ON THE WRAPPER, and `tier` is passed through EXACTLY as
  // actorFit returned it. A live node gets the model it wears now, even when
  // this work was written by an earlier generation; a missing node gets no
  // invented chip.
  return (
    <span className={'docket-actor fit-' + fit} title={why ?? undefined}>
      {/* the ellipsis lives on the NAME element, not on this inline-flex
          wrapper: text-overflow does nothing on a flex container, which is
          why the long name used to run under the Dismiss button instead of
          truncating (Astra review 2026-09-05) — hence `nameClass` */}
      <AgentName id={actor.node} tier={tier} nameClass="docket-actor-name"
        onFocus={onFocusAgent
          ? (id) => { close?.(); onFocusAgent(id) }
          : undefined} />
    </span>
  )
}

/** The by-agent grouping's heading: the agent itself, not a word about it.
 *
 *  ⚠ THE HEADING KEEPS ITS OWN TYPOGRAPHY — the stylesheet hands `.cc-name`
 *  the heading's font back, so this adds a chip and a click, not a restyle. */
function GroupAgentHead({ agent, items, facts, onFocusAgent, close }: {
  agent: string
  items: WorkItem[]
  facts: Map<string, NodeFacts>
  onFocusAgent?: (agentId: string) => void
  close?: () => void
}) {
  const { fit, tier, why } = groupIdentity(items, facts)
  return (
    <span className={'docket-group-agent' + (fit ? ' fit-' + fit : '')}>
      <AgentName id={agent} tier={tier} why={why} nameClass="docket-group-name"
        onFocus={onFocusAgent
          ? (id) => { close?.(); onFocusAgent(id) }
          : undefined} />
    </span>
  )
}

/** The item's readable name. The slug IS the name — there is no other
 *  identifier and no fallback; the server never serves an item without one. */
export const itemName = (item: WorkItem): string => item.slug

/** The name in the DETAIL pane: plain selectable text, no control.
 *
 *  ⚠ THIS WAS A BUTTON AND THE USER REMOVED IT (2026-09-05, twice — first from
 *  the list, then from here, from screenshots). A padded bordered copy chip
 *  ate the row's metadata space and truncated the agent name beside it to
 *  "c…", and it read as a control where the reader wanted a label. There is
 *  now NO copy affordance anywhere in this panel: the name is selectable text
 *  and the browser's own copy does the job. Do not reintroduce one without a
 *  new ruling. */
function SlugText({ item }: { item: WorkItem }) {
  return (
    <span className="docket-slug-text" data-copy-ticket-title={item.title}
      >
      {itemName(item)}
    </span>
  )
}

export function DocketToolbarButton({ summary, onClick, label, org }: {
  summary?: { attention: number; active: number; raises?: [string, number][] } | null
  onClick?: () => void
  /** the v3 compact header's name for this icon-only button: its
   *  `aria-label`, never visible text (user 2026-09-29). Absent everywhere
   *  else, so the button is byte-identical in every surface that already
   *  renders it. */
  label?: string
  /** the open organization. With it, a flag the user has just dismissed
   *  leaves the glow and the dot on the click (user 2026-09-30, attndismiss.ts)
   *  and the dot counts only this organization's tickets, like the inbox dot.
   *  Without it (older surfaces), both read their sources as they come. */
  org?: string
}) {
  const { attention: served, active } = summary ?? { attention: 0, active: 0 }
  useDismissedAttention()
  // ⚠ ONLY A MANUAL FLAG LIGHTS THIS BUTTON (user 2026-09-30: a question
  // attached to a ticket lit both this and the Inbox, "two things" for one).
  // The served count holds every ticket with a manual flag OR an open
  // question (ledger `_work_attention`); the same payload lists the manual
  // raises (`raises`), so the glow counts those the user has not dismissed.
  // A ticket with both still glows here for its flag, and the Inbox lights
  // for its question: two real things. An engine that lists no raises
  // shows the served count.
  const attention = org && summary?.raises ? manualNow(org, summary.raises) : served
  const hasAttn = attention > 0
  // count > 0 is load-bearing: `{count && ...}` renders a literal `0` in React
  const count = hasAttn ? attention : active
  // The standing dot (user ruling 2026-09-12) reads the aggregate the taskbar
  // pulse reads. ORG-SCOPED when the organization is known (user 2026-09-30,
  // as for the inbox dot): a ticket in another organization cannot be seen
  // from this window's docket, so it does not light this dot.
  // The dot is aria-hidden, so the title carries the same claim in words —
  // see AskBell for why an icon-only indicator has to say itself twice.
  const pending = usePendingAttention()
  const flagged = org ? flaggedNow(org).length : pending.docket
  const waiting = flagged > 0
  return (
    <button className={'iconbtn docket-bell' + (hasAttn ? ' glow' : '')}
      aria-label={label}
      title={(hasAttn
        ? `work docket — ${attention} item(s) need attention`
        : 'work docket')
        + (waiting ? ` — ${flagged} ticket(s) still waiting on you` : '')}
      onClick={onClick}>
      <DocketIcon fontSize="inherit" />
      {waiting && <i className="attn-dot" aria-hidden="true" />}
      {count > 0 && (
        <b className={'eye-count' + (hasAttn ? ' docket-attn asks' : '')}>
          {count}</b>
      )}
    </button>
  )
}

/** the owner-less group's heading — named explicitly rather than left as a
 *  silent remainder at the bottom of the list (user 2026-09-05) */
export const UNASSIGNED = 'Unassigned'
const EMPTY_ITEMS: WorkItem[] = []

export interface Section {
  key: string
  heading: string | null
  items: WorkItem[]
  /** styling hook for the two appended groups, so they read as set apart
   *  from current work rather than as two more status buckets */
  tone?: 'backlog' | 'archive'
  /** the AGENT this group is named after, when the heading is an agent id and
   *  not a word. Set only by the by-agent grouping, and never for the
   *  owner-less group — `Unassigned` is a label, not a name that resolves. */
  agent?: string
}

/** The identity a GROUP HEADING may claim.
 *
 *  ⚠ THE CHIP APPEARS ONLY WHEN EVERY OWNER IN THE GROUP ATTRIBUTES THE SAME
 *  MODEL. One heading names one agent, but its group can contain current,
 *  retired, missing, or mixed references. If those references do not resolve
 *  to one fit/tier, the heading claims no single model and says why. */
export function groupIdentity(items: WorkItem[], facts: Map<string, NodeFacts>):
  { fit?: ActorFit; tier?: string; why: string | null } {
  const seen = new Map<string, { fit: ActorFit; tier?: string }>()
  for (const it of items) {
    const r = actorFit(it.owner, facts)
    seen.set(r.fit + '/' + (r.tier ?? ''), r)
  }
  // an empty group is not a disagreement (and never reaches the screen)
  if (seen.size === 0) return { why: null }
  const only = seen.size === 1 ? [...seen.values()][0] : undefined
  if (!only) {
    return {
      why: 'this group holds references with different status or model '
        + 'identity, so no one model can be attributed to the group',
    }
  }
  return { fit: only.fit, tier: only.tier, why: FIT_WHY[only.fit] }
}

/** One rendered line: the item, how deep it sits, and how many children of
 *  ITS OWN are in this same section. */
export interface DocketRowInfo {
  item: WorkItem
  depth: number
  kids: number
}

/** One section's flat, server-ordered list as the nested display order.
 *
 *  ⚠ THE SERVER'S ORDER IS STILL THE ORDER: this only re-parents, so there is
 *  no second comparator to drift out of step with `ledger.work_list`.
 *  ⚠ A parent in ANOTHER section is not a parent here — the child renders as a
 *  root rather than vanishing, because losing a row would hide work.
 *  ⚠ It cannot hang on a cycle: the walk is bounded and strays are appended,
 *  so a bad document costs nesting and never the list. */
export function nestRows(items: WorkItem[],
                         collapsed: ReadonlySet<string>): DocketRowInfo[] {
  const here = new Set(items.map((i) => i.slug))
  const kids = new Map<string, WorkItem[]>()
  const roots: WorkItem[] = []
  for (const it of items) {
    const p = it.parent && here.has(it.parent) && it.parent !== it.slug
      ? it.parent : null
    if (!p) { roots.push(it); continue }
    const list = kids.get(p)
    if (list) list.push(it)
    else kids.set(p, [it])
  }
  // ⚠ REACHABILITY IGNORES THE FOLD; the display walk applies it. "Not drawn
  // because you folded it" and "not drawn because nothing leads here" are
  // different states, and only the second is rescued below.
  const reachable = new Set<string>()
  const mark = (it: WorkItem) => {
    if (reachable.has(it.slug)) return
    reachable.add(it.slug)
    for (const k of kids.get(it.slug) ?? []) mark(k)
  }
  for (const r of roots) mark(r)

  const out: DocketRowInfo[] = []
  const seen = new Set<string>()
  const walk = (it: WorkItem, depth: number) => {
    if (seen.has(it.slug)) return
    seen.add(it.slug)
    const mine = kids.get(it.slug) ?? []
    out.push({ item: it, depth, kids: mine.length })
    if (collapsed.has(it.slug)) return
    for (const k of mine) walk(k, depth + 1)
  }
  for (const r of roots) walk(r, 0)
  // only what a CYCLE stranded — never what a fold hid
  for (const it of items) if (!reachable.has(it.slug)) walk(it, 0)
  return out
}

/** Every ancestor of `slug` present in `items`, nearest first — what has to be
 *  expanded for a row to be on screen at all. Bounded against a cycle. */
export function ancestorsOf(items: WorkItem[], slug: string): string[] {
  const by = new Map(items.map((i) => [i.slug, i]))
  const out: string[] = []
  const seen = new Set<string>([slug])
  let cur = by.get(slug)?.parent ?? null
  while (cur && by.has(cur) && !seen.has(cur)) {
    seen.add(cur)
    out.push(cur)
    cur = by.get(cur)?.parent ?? null
  }
  return out
}

// ---- SEARCH (add-search-to-the-work-docket)
//
// LOCAL, NOT A BACKEND ROUTE, and that is a decision taken against the real
// data contract rather than a shortcut. `getWorkItems(slug, true, true)`
// already asks for all three groups on every five-second poll, and
// `ledger.work_list` answers with the FULL `_work_view` per item (it only
// trims for `compact`, which this renderer never requests). So the four
// searched fields are ALREADY resident for every row of every group before a
// key is pressed: searching them costs no request, and the ticket's "do not
// fetch full ticket histories on every keystroke" is satisfied by
// construction rather than by a cache somebody has to keep correct.
//
// ⚠ AND THE VISIBILITY RULE COMES FOR FREE. `work_list` has already applied
// `_work_can_read` for this viewer, so a local filter cannot surface an item
// the reader may not see. A server-side `?q=` would have had to re-derive that
// rule in a second place, which is exactly how two copies of a permission
// check drift apart.

/** The text one item is searched by — and deliberately nothing else.
 *
 *  The four field groups the ticket names: the title, the readable slug, the
 *  CURRENT description, and the LATEST progress summaries (both lists, because
 *  "what I did" and "what I am about to do" are equally what a reader
 *  remembers). History, evidence, acceptance and the scope record are NOT
 *  searched even though the payload carries some of them: a hit on text the
 *  row does not show reads as a false positive, because the reader cannot see
 *  why the row matched.
 *
 *  ⚠ LOWERCASED ONCE, HERE. Every caller compares against an already-lowercase
 *  query, so no keystroke ever re-normalises a description. */
export function searchText(it: WorkItem): string {
  return [
    it.title ?? '', it.slug ?? '', it.objective ?? '',
    ...(it.done_so_far ?? []), ...(it.working_on_next ?? []),
  ].join('\n').toLowerCase()
}

/** The query as terms. Whitespace-separated, lowercased, empties dropped.
 *
 *  ⚠ SEVERAL WORDS MEAN "ALL OF THESE", NOT "THIS EXACT PHRASE". A reader
 *  types what they remember, not what was written: `search docket` has to find
 *  "Add search to the Work Docket", and as one literal substring it would not.
 *  A single word is still a plain substring test, so this can only ever match
 *  MORE than a phrase search would, never less. */
export function queryTerms(q: string): string[] {
  return q.toLowerCase().split(/\s+/).filter(Boolean)
}

/** Every term present somewhere in the haystack, in any order, across any of
 *  the searched fields. An empty term list matches everything — "no query" is
 *  not "no results". */
export function matchesTerms(hay: string, terms: readonly string[]): boolean {
  for (const t of terms) if (!hay.includes(t)) return false
  return true
}

/** One group, narrowed.
 *
 *  ⚠ AN EMPTY QUERY RETURNS THE INPUT ARRAY ITSELF — not a copy, not a
 *  re-filter. `sortItems` keeps the same contract for the same reason: the
 *  unsearched docket must be the exact array the rest of this panel was
 *  already deriving from, so turning search off cannot change identity,
 *  order, or a single downstream memo. */
export function filterItems(items: WorkItem[], terms: readonly string[],
                            hay: (it: WorkItem) => string): WorkItem[] {
  if (!terms.length) return items
  return items.filter((it) => matchesTerms(hay(it), terms))
}

/** A `searchText` that remembers, keyed on the ITEM OBJECT itself.
 *
 *  ⚠ THIS IS THE WHOLE PERFORMANCE STORY, so it is worth saying why it is a
 *  WeakMap and not a `useMemo`. The poll hands the panel brand-new arrays
 *  every five seconds, and each filtered group is a fresh `[]` for as long as
 *  its checkbox is unticked — so a memo keyed on the arrays would miss on
 *  virtually every render and put description normalisation back on the
 *  keystroke path, which is the one thing the ticket rules out. Keyed on the
 *  item, each ticket's text is built ONCE for as long as that object lives:
 *  every keystroke between two polls is pure `includes()` over strings that
 *  already exist.
 *
 *  ⚠ AND IT NEEDS NO EVICTION. The entry dies with the object the next poll
 *  replaced, so a docket left open for a day cannot accumulate a cache. The
 *  flip side — the reason this is only ever used on polled data — is that a
 *  MUTATED item would keep its old text; every item here is replaced whole by
 *  the next response, never edited in place. */
export function makeHaystack(): (it: WorkItem) => string {
  const cache = new WeakMap<WorkItem, string>()
  return (it: WorkItem) => {
    const hit = cache.get(it)
    if (hit !== undefined) return hit
    const text = searchText(it)
    cache.set(it, text)
    return text
  }
}

/** The fold a SEARCH renders through: none of it.
 *
 *  Module-level so its identity is stable — handed to `nestRows` on every
 *  searching render, it must not look like a new set each time. */
/** The search box both dockets share: input, clear button and live match count.
 *  The count region stays mounted so assistive tech is already watching it; the
 *  clear is a real button because the native one is not keyboard-reachable. */
export function DocketSearchBox({ searchId, query, setQuery, boxRef, onKeyDown, onClear, count,
  placeholder = 'Search tickets…', ariaLabel = 'Search work items by title, name, description or latest progress',
  inputProps }: {
  searchId: string
  query: string
  setQuery: (q: string) => void
  boxRef: RefObject<HTMLInputElement | null>
  onKeyDown: (e: ReactKeyboardEvent<HTMLInputElement>) => void
  onClear: () => void
  count: string
  placeholder?: string
  ariaLabel?: string
  /** extra input attributes: settings search makes the box a combobox over its results */
  inputProps?: InputHTMLAttributes<HTMLInputElement>
}) {
  return (
    <div className="docket-search" role="search">
      <input {...inputProps} data-stall-id="search" ref={boxRef} type="search" className="docket-search-input"
        id={`${searchId}-q`}
        placeholder={placeholder}
        aria-label={ariaLabel}
        aria-describedby={`${searchId}-n`}
        autoComplete="off" spellCheck={false}
        value={query} onChange={(e) => setQuery(e.target.value)}
        onKeyDown={onKeyDown} />
      {query !== '' && (
        <button type="button" className="docket-search-clear"
          aria-label="Clear search" title="Clear search (Esc)"
          onClick={onClear}>
          <CloseIcon fontSize="inherit" />
        </button>
      )}
      <span id={`${searchId}-n`} className="dim docket-search-count"
        role="status" aria-live="polite">{count}</span>
    </div>
  )
}

/** THE ONE DOCKET CONTROL BAR, shared by the org docket and an agent's or
 *  team's docket tab so the two cannot drift (user 2026-10-13: "keep it
 *  minimal and small but streamlined and clean"). One wrapping row: heading,
 *  search, then the view options — the two filters and the two orders.
 *
 *  ⚠ `disclosure` IS THE ORG DOCKET'S ALONE. There the options fold behind the
 *  sliders button when the panel is narrow (the container query in styles.css
 *  decides, never this component), and the SAME mounted controls show inline
 *  when it is wide. A desk tab has no disclosure: its controls stay visible.
 *
 *  ⚠ THE SORT CAPTION IS NOT GONE, it is quiet. It is the sort select's tooltip
 *  and its accessible description, so it still reads the mode (and says
 *  "inside each group" when grouped) without a sentence on the bar. */
function DocketControlBar({ idBase, heading, search, disclosure,
  showArchived, onShowArchived, archivedCount,
  showBacklog, onShowBacklog, backlogCount,
  team, onTeam,
  groupMode, onGroup, sortMode, onSort }: {
  /** prefix for the controls' ids: `<idBase>-group`, `-sort`, `-view-options` */
  idBase: string
  heading?: ReactNode
  search: ComponentProps<typeof DocketSearchBox>
  disclosure?: { open: boolean; setOpen: (f: (open: boolean) => boolean) => void
                 toggleRef: RefObject<HTMLButtonElement | null> }
  showArchived: boolean
  onShowArchived: (show: boolean) => void
  archivedCount?: number
  showBacklog: boolean
  onShowBacklog: (show: boolean) => void
  backlogCount?: number
  team?: boolean
  onTeam?: (team: boolean) => void
  continuedSelection?: string
  onShown?: (id: string | null) => void
  groupMode: DocketGroupMode
  onGroup: (m: DocketGroupMode) => void
  sortMode: DocketSortMode
  onSort: (m: DocketSortMode) => void
}) {
  const why = (SORT_MODES.find((s) => s.value === sortMode)?.why ?? SORT_MODES[0]!.why)
    + (groupMode !== 'none' ? ', inside each group' : '')
  const optionsId = `${idBase}-view-options`
  return (
    <>
      {heading}
      <DocketSearchBox {...search} />
      {/* user 2026-09-11: the words became the sliders glyph, and the ×
          that sat beside them is gone. That × was this modal's alone and it
          duplicated what the frame already provides: the backdrop closes an
          unpinned docket, Escape closes it, and a pinned one gets PinFrame's
          own × in the window bar.
          ⚠ THE LABEL IS NOT DECORATION. With the words gone, `aria-label`
          is the only accessible name this control has. The caret stays
          because it is what says visually that something opens, which
          `aria-expanded` says only to a screen reader. */}
      {disclosure && (
        <button ref={disclosure.toggleRef} type="button" className="docket-options-toggle"
          title="View options" aria-label="View options"
          aria-expanded={disclosure.open} aria-controls={optionsId}
          onClick={() => disclosure.setOpen(open => !open)}>
          <TuneIcon fontSize="inherit" />{disclosure.open ? '▴' : '▾'}</button>
      )}
      <div id={optionsId} className="docket-options" data-open={disclosure?.open ?? true}
        role="group" aria-label="Docket view options">
        <div className="docket-sortbar">
          {/* each label wraps WITH its select, never apart from it */}
          <span className="docket-ctl">
            <label className="docket-ctl-label" htmlFor={`${idBase}-group`}>Arrange</label>
            <select id={`${idBase}-group`} className="docket-group-select" value={groupMode}
              title="How the list is grouped"
              onChange={(e) => onGroup(e.target.value as DocketGroupMode)}>
              {GROUP_MODES.map((g) =>
                <option key={g.value} value={g.value}>{g.label}</option>)}
            </select>
          </span>
          <span className="docket-ctl">
            <label className="docket-ctl-label" htmlFor={`${idBase}-sort`}>Sort</label>
            <select id={`${idBase}-sort`} className="docket-sort-select" value={sortMode}
              title={'Order: ' + why} aria-describedby={`${idBase}-sort-why`}
              onChange={(e) => onSort(e.target.value as DocketSortMode)}>
              {SORT_MODES.map((s) =>
                <option key={s.value} value={s.value}>{s.label}</option>)}
            </select>
          </span>
          {/* ⚠ THE CAPTION READS THE MODE. It used to be the literal sentence
              "most recently updated first", which was true of the only order
              there was; leaving it while adding two more would have made the
              panel state an order it was not in. */}
          <span id={`${idBase}-sort-why`} className="docket-sort-why">{why}</span>
        </div>
        <div className="docket-filterbar">
          {onTeam && (
            <label className="docket-check docket-team"
              title="include work items owned by any descendant of this agent">
              <input type="checkbox" checked={!!team}
                onChange={(e) => onTeam(e.target.checked)} />
              Team
            </label>
          )}
          <label className="docket-check docket-showarchived"
            title="include archived work items — done items an hour after their last docket update, dropped items at once">
            <input type="checkbox" checked={showArchived}
              onChange={(e) => onShowArchived(e.target.checked)} />
            Show archived
            {archivedCount != null && archivedCount > 0
              && <span className="docket-check-n"> · {archivedCount}</span>}
          </label>
          <label className="docket-check docket-showbacklog"
            title="include work that has not been approached or approved yet">
            <input type="checkbox" checked={showBacklog}
              onChange={(e) => onShowBacklog(e.target.checked)} />
            Show backlogged
            {backlogCount != null && backlogCount > 0
              && <span className="docket-check-n"> · {backlogCount}</span>}
          </label>
        </div>
      </div>
    </>
  )
}

const NO_FOLD: ReadonlySet<string> = new Set<string>()

/** ⚠ ONLY A MANUAL FLAG MAKES A TICKET AN ATTENTION ROW (user 2026-09-30: a
 *  question attached to a ticket lit both the Work button and the Inbox — "two
 *  things" for one). The backend's `effective_attention` is also true for an
 *  open question; that question is answered in the Inbox, so here the ticket
 *  keeps its own status and says `question waiting` instead (`questionWaiting`).
 *  The Attention view already reads `manual_attention` for the same reason
 *  (attention/feed.ts). */
export const flaggedForUser = (it: WorkItem): boolean =>
  it.effective_attention && it.attention_sources.includes('manual')

/** An attached question is still open and the user has not just answered it.
 *  Answering hides it on the click (../asksubmitted); callers re-render on
 *  `useSubmittedAsks`. */
export const questionWaiting = (it: WorkItem): boolean =>
  it.questions.some((q) => !askSubmitted(q.ask_id))

/** The whole list, in order. The contract this function exists to keep: the
 *  backlog and the archive are ALWAYS the last two sections, in that order, in
 *  every grouping mode — so ticking a box can only ever add something to the
 *  bottom of the list. */
export function buildSections(mode: DocketGroupMode, active: WorkItem[],
                              backlog: WorkItem[], archived: WorkItem[],
                              ownerName: (it: WorkItem) => string): Section[] {
  const out: Section[] = []
  const rest = active

  if (mode === 'status') {
    const bucket = (it: WorkItem): string => {
      if (flaggedForUser(it)) return 'attention'
      if (STATUS_GROUPS.some((g) => g.key === it.status)) return it.status
      return 'other'
    }
    for (const g of STATUS_GROUPS) {
      const items = rest.filter((it) => bucket(it) === g.key)
      if (items.length) out.push({ key: 'st:' + g.key, heading: g.heading, items })
    }
  } else if (mode === 'agent') {
    const groups = new Map<string, WorkItem[]>()
    for (const it of rest) {
      const who = ownerName(it)
      const list = groups.get(who)
      if (list) list.push(it)
      else groups.set(who, [it])
    }
    // A Map keeps insertion order, and rows arrive newest-first, so the agents
    // come out in order of their most recent activity WITHOUT a second sort —
    // and therefore without a second chance to disagree with the server.
    for (const [who, items] of groups) {
      // the id travels SEPARATELY from the heading text, so the renderer
      // never guesses whether a heading is a name: `Unassigned` is a word
      if (who !== UNASSIGNED) {
        out.push({ key: 'ag:' + who, heading: who, items, agent: who })
      }
    }
    const un = groups.get(UNASSIGNED)
    // last, and always named rather than left as a silent remainder
    if (un) out.push({ key: 'ag:unassigned', heading: UNASSIGNED, items: un })
  } else if (rest.length) {
    out.push({ key: 'all', heading: null, items: rest })
  }

  // ALWAYS LAST, ALWAYS IN THIS ORDER, in every mode: ticking a filter may only
  // ever append a section to the bottom of the list (user 2026-09-05).
  if (backlog.length) {
    out.push({
      key: 'backlog', tone: 'backlog', items: backlog,
      heading: 'Backlogged — not yet approached',
    })
  }
  if (archived.length) {
    out.push({ key: 'archive', tone: 'archive', items: archived, heading: 'Archived' })
  }
  return out
}

export function DocketModal({ slug, toast, close, tree, onFocusAgent,
  jumpTo, jumpSeq, onJumpHandled, onOpenMail, onOpenDoc }: {
  slug: string
  toast: ToastFn
  close: () => void
  tree: TreePayload
  /** the existing presented-document agent navigation (gallery.tsx's
   *  DocPane) — user ruling 2026-09-05: agent identities in a mail-idiom
   *  detail pane are clickable links using this exact behavior everywhere
   *  it appears, docket included. */
  onFocusAgent?: (agentId: string) => void
  /** open AT this item: a tool chip's docket link names the item a work write
   *  acted on (user 2026-09-05). Consumed once — see the effect below. */
  jumpTo?: string | null
  /** the REQUEST's own identity, so a repeat click on the same target is a
   *  new request while an unrelated repoll is not (`jumpKey`) */
  jumpSeq?: number | null
  onJumpHandled?: () => void
  /** open a mail reference somewhere that actually owns a mailbox. The docket
   *  does not: the three boxes (the user's, the org's, a node's) are three
   *  different panels, and only the shell above this one can route between
   *  them.
   *
   *  ⚠ IT IS OPTIONAL, AND `handles` FOLLOWS IT. Absent, a mail token renders
   *  "not from here" — which stays TRUE, because nothing here would open it.
   *  Advertising mail unconditionally and then dropping the click on the floor
   *  is the live-looking control that does nothing. */
  onOpenMail?: (ref: TypedRef) => void
  /** open a document in the reader it belongs to: ONE CLASS OF READER (docket
   *  several-instances-of-the-same-modal-team-slots-i, USER 2026-10-20
   *  19:03:28Z) — an open reader that can show it, or its own agent's. The
   *  shell routes it; without one, the docket's own reader below stands in. */
  onOpenDoc?: (id: string) => void
}) {
  // ⚠ ONE DOCUMENT READER, OPENED BY REFERENCE. The reader is `DocReader`, the
  // same one the canvas chips open, so the fetch is the EXACT get by id: it
  // tells "still loading" from "no such document" by itself, which is the
  // judgement this panel cannot make (it holds no document list).
  const [docView, setDocView] = useState<string | null>(null)
  const categoryId = useId()
  const searchId = useId()
  const [optionsOpen, setOptionsOpen] = useState(false)
  const optionsToggle = useRef<HTMLButtonElement>(null)
  // ⚠ SEARCH IS THE ONLY VIEW STATE THAT NARROWS, AND IT OWNS NOTHING ELSE.
  // It is a query string and nothing more: the selection, both folds, the
  // arrangement, the sort and the two category toggles are never written by
  // it. That is WHY "clearing the search restores the prior view" holds — not
  // because anything is saved and put back, but because nothing was ever
  // disturbed to begin with. Anything that starts mutating those from here
  // breaks the guarantee silently.
  //
  // ⚠ AND IT IS DECLARED HERE, ABOVE `escClose`, ON PURPOSE. Escape has to be
  // able to see the query — see the search arm below.
  const [query, setQuery] = useState('')
  const searchBox = useRef<HTMLInputElement>(null)
  const clearSearch = useCallback(() => {
    setQuery('')
    // the ✕ is a control the keyboard can reach, so it must not strand focus
    // on a button that has just removed its own reason to exist
    searchBox.current?.focus()
  }, [])
  // ⚠ ESCAPE BELONGS TO THE TOP-MOST THING ON SCREEN. Both listeners sit on
  // `window`, so an unguarded Escape with the reader open closes the reader
  // AND the docket underneath it — the user asked to back out of a document
  // and lost the panel they were reading from.
  //
  // ⚠ THE SEARCH ARM IS HERE AND NOT ON THE INPUT, because `useEsc` listens on
  // `window` in the CAPTURE phase: by the time the input's own keydown ran,
  // the panel would already have closed underneath the reader who only meant
  // to clear their query. It is scoped to FOCUS, not merely to "a query
  // exists" — Escape with the cursor elsewhere still closes the docket, which
  // is what every other panel does and what the reader expects.
  const escClose = useCallback(() => {
    if (docView) return
    const box = searchBox.current
    if (box && box.value && box.ownerDocument.activeElement === box) {
      clearSearch(); return
    }
    if (optionsOpen && optionsToggle.current?.getClientRects().length) {
      setOptionsOpen(false); optionsToggle.current.focus()
    } else close()
  }, [docView, close, optionsOpen, clearSearch])
  // ⚠ AND A PINNED DOCKET DOES NOT CLOSE ITSELF TO GET OUT OF THE WAY. Every
  // jump below hands `navClose` down instead of `close`: centred, the panel
  // covers what it just opened and must go; pinned, it is a window the user
  // placed beside it. The header close button and Escape keep the real one.
  const navClose = useCallback(() => closeIfCentred('docket', close, slug), [close, slug])
  const [showArchived, setShowArchived] = useState(false)
  const [showBacklog, setShowBacklog] = useState(false)
  const [groupMode, setGroupMode] = useState<DocketGroupMode>(readGroupMode)
  const [sortMode, setSortMode] = useState<DocketSortMode>(readSortMode)
  const [bump, setBump] = useState(0)
  // ⚠ EVERYTHING REMEMBERED IS SCOPED TO THE ORG IT CAME FROM. This panel can
  // be handed a different `slug` while mounted; without the tag, the previous
  // org's cached rows and selected id would survive that change and the pane
  // would render one org's item while every action on it addressed another's
  // URL (Astra review 2026-09-05). Comparing the tag during RENDER rather than
  // clearing in an effect also means there is no frame in which the stale rows
  // are still on screen.
  const selectionScope=readerScope('work',slug)
  const resume=useReaderResume(slug,'docket')
  const [sel, setSel] = useState<{ slug: string; id: string } | null>(null)
  const work = useWorkItems(slug, showArchived, showBacklog, 5000, bump, { query, sort: sortMode }, selectionScope,
    sel?.slug === slug ? sel.id : resume)
  const data = work.value
  useOpenCommit('docket',slug,!!data && !work.status.loading)
  useOpenCommit('archive',slug,showArchived && !!data?.archived && !work.status.loading)
  const navigation = useRef({ slug, sequence: 0 })
  if (navigation.current.slug !== slug) navigation.current = { slug, sequence: 0 }
  useEffect(() => () => { ++navigation.current.sequence }, [])
  const [located, setLocated] = useState<{ slug: string; item: WorkItem } | null>(null)

  const active = data?.items ?? EMPTY_ITEMS
  // while a toggle's first fetch is in flight the cached group keeps showing,
  // so the list grows once and never blinks
  const archived = showArchived ? (data?.archived ?? EMPTY_ITEMS) : EMPTY_ITEMS
  const backlog = showBacklog ? (data?.backlogged ?? EMPTY_ITEMS) : EMPTY_ITEMS
  const actorIds = useMemo(() => itemActorIds([...active, ...archived, ...backlog]),
    [active, archived, backlog])
  const facts = useNodeFacts(slug, tree, actorIds)
  const archivedCount = data?.counts?.archived ?? 0
  const backlogCount = data?.counts?.backlogged ?? 0

  const ownerName = useCallback((it: WorkItem) => it.owner?.node ?? UNASSIGNED, [])

  // ---- THE SEARCH, APPLIED TO EXACTLY THE THREE ARRAYS ABOVE
  //
  // ⚠ IT NARROWS WHAT IS ALREADY SHOWN — it never reaches past a toggle. The
  // two filtered groups are `[]` here whenever their checkbox is off, so a
  // query physically cannot find a backlogged or archived ticket the reader
  // has not asked to see. That is the ticket's "respects the current view"
  // requirement met by construction, not by a second rule that could disagree
  // with the checkboxes later.
  //
  // ⚠ AND THE HAYSTACK IS CACHED ON THE ITEM OBJECT, NOT ON THE ARRAY — see
  // `makeHaystack` for why that distinction is the whole performance story.
  // One cache for the life of the panel; its entries turn over with the poll.
  const hay = useMemo(makeHaystack, [])
  const terms = useMemo(() => queryTerms(query), [query])
  const searching = terms.length > 0
  const shownActive = useMemo(
    () => filterItems(active, terms, hay), [active, terms, hay])
  const shownBacklog = useMemo(
    () => filterItems(backlog, terms, hay), [backlog, terms, hay])
  const shownArchived = useMemo(
    () => filterItems(archived, terms, hay), [archived, terms, hay])

  // ⚠ SORTED BEFORE GROUPING, and that ordering is load-bearing. Both
  // `buildSections` and `nestRows` PRESERVE the order they are handed —
  // filtering, first-appearance bucketing and re-parenting all do — so sorting
  // the flat lists here puts siblings in the chosen order inside their parent
  // and inside their group, without either of those two ever growing a
  // comparator of its own. The search narrows BEFORE this for the same reason:
  // it is one more order-preserving filter, so it cannot re-order anything.
  const sections = useMemo(
    () => buildSections(groupMode,
                        sortItems(shownActive, sortMode),
                        sortItems(shownBacklog, sortMode),
                        sortItems(shownArchived, sortMode), ownerName),
    [groupMode, sortMode, shownActive, shownBacklog, shownArchived, ownerName])
  const rowCount = sections.reduce((n, s) => n + s.items.length, 0)
  /** how many rows the ENABLED views hold before the query — the denominator
   *  the match readout is honest about, so "3 of 40" never counts a group the
   *  reader has switched off */
  const searchableCount = active.length + backlog.length + archived.length

  // selection BY ID, not index — the list repolls under the user (G5)
  const selId = sel?.slug === slug ? sel.id : null
  // ⚠ CLEARED BY ANY DELIBERATE SELECTION. The notice answers ONE click; left
  // standing it would reappear the moment the reader deselected a row, long
  // after the reference that caused it.
  const setSelId = useCallback((id: string | null) => {
    ++navigation.current.sequence
    setMissedJump(null)
    setLocated(null)
    setSel(id ? { slug, id } : null)
  }, [slug])
  const pickRow = useCallback((id: string) => {
    ++navigation.current.sequence
    setMissedJump(null)
    setLocated(null)
    setSel(previous => previous?.slug === slug && previous.id === id ? null : { slug, id })
  }, [slug])
  // ⚠ ORDER IS THE POINT. The CURRENT response is written LAST, so it wins over
  // anything held from an earlier one. Written the other way round — caches
  // last — an item that had just been reopened or promoted out of the archive
  // would be overwritten by its own stale archived copy, and the detail pane
  // would show the status and description it used to have (Astra review
  // 2026-09-05).
  const allKnown = useMemo(() => {
    const map = new Map<string, WorkItem>()
    // References carry identity/group membership only. They make hidden-group
    // links resolvable without fetching those groups' descriptions or records.
    // Reference-only selections enter DocketPane's hydration branch; they
    // never render as full rows or details until the group/item read returns.
    for (const item of data?.references ?? []) map.set(item.slug, { ...item, view: 'list' } as unknown as WorkItem)
    for (const item of (data?.archived ?? [])) map.set(item.slug, item)
    for (const item of (data?.backlogged ?? [])) map.set(item.slug, item)
    for (const item of active) map.set(item.slug, item)
    return map
  }, [active, data?.references, data?.archived, data?.backlogged])
  const selected = allKnown.get(selId ?? '') ?? (located?.slug === slug
    && located.item.slug === selId ? located.item : undefined)
  const cur = useSelectedWork(slug, selId, selected, showArchived, showBacklog, query.trim() !== '')
  useEffect(() => { if(cur) rememberReaderItem(selectionScope,cur.slug) },[selectionScope,cur?.slug])
  useEffect(() => {
    if (located && (located.slug !== slug || located.item.slug !== selId
        || allKnown.has(located.item.slug))) setLocated(null)
  }, [located, slug, selId, allKnown])
  const asksById = new Map<string, AskInfo>((tree.asks ?? []).map((a) => [a.id, a]))

  // ---- names in prose become links to the item or the agent they name
  //
  // Built from `allKnown` and from the tree this panel was handed — exactly
  // what this org served this viewer — so a name from another org is in
  // neither map and is never marked. Same-org by construction, not by a check
  // somebody can forget.
  //
  // ⚠ AGENTS COME FROM `facts`, THE LIVE TREE: only a name that still resolves
  // to somebody links, and the tier it carries is that agent's CURRENT model,
  // which is what a mention navigates to. An agent dissolved out of the tree
  // leaves prose as prose.
  const refIndex = useMemo(
    () => buildMentionIndex(
      allKnown.values(),
      [...facts].map(([id, f]) => [id, f.tier] as const)),
    [allKnown, facts])
  // ---- and the CANONICAL references (`@item:org/slug`) in the same prose
  //
  // ⚠ A SEPARATE ITEM MAP, NOT `refIndex`. That one deliberately merges items
  // and agents into one namespace where a colliding name resolves to the item
  // — the right rule for a bare word. A canonical token has already said which
  // kind it means, so asking the merged map would let the bare-name collision
  // rule overrule an explicit `@agent:` token.
  //
  // ⚠ THE ITEM MAP IS AUTHORITATIVE HERE AND NOWHERE ELSE. This panel holds
  // every item the org served — active, archived and backlogged — so it can
  // say, truthfully, that a named item does not exist. Until the first
  // response lands it says `loading` instead, which is NOT the same claim: an
  // empty map would report every real reference as missing for as long as the
  // fetch takes, which is exactly when the panel is being read.
  //
  // ⚠ `handles` IS DERIVED FROM WHAT IS WIRED UP, NOT DECLARED. Items and
  // agents are always openable here; a document is openable because this
  // component now renders its own reader; mail is openable ONLY when a caller
  // handed down `onOpenMail`. Written as a literal list it would drift the
  // moment one of those callbacks was dropped from a call site, and the chip
  // would keep advertising an opener that no longer exists.
  //
  // ⚠ AND `docs` STAYS UNSET ON PURPOSE. This panel holds no document list, so
  // it must not judge one: `undefined` means "do not judge — the destination
  // will", and the destination is the reader below, which reports "could not
  // load the document: …" from the exact GET. An empty Map here would call
  // every real document missing.
  // an unresolved placeholder is not evidence the agent exists
  const settled = useMemo(() => new Map([...facts].filter(([, f]) => !f.unresolved)), [facts])
  const agentOutcome = useAgentOutcome(slug, settled, tree?.foreground)
  const refName = useRefNames(slug)
  const threadRefs = useThreadRefs(slug, refName)
  const feedRefs = useFeedRefs(slug)
  const refWorld = useMemo<RefWorld>(() => {
    // apps and panels open from anywhere (`useRefRoutes`): one engine request; a hub thread opens in the window's
    // org mailbox, and its own verdict says "not from here" where the window has none (`thread` below)
    // a feed opens in Hubchat or the window's org mailbox (feedrefs.ts `openResolvedFeed`), from anywhere
    const handles = new Set<RefKind>(['item', 'agent', 'doc', 'app', 'panel', 'thread', 'feed'])
    if (onOpenMail) handles.add('mail')
    return {
      org: slug,
      items: data ? undefined : 'loading',
      boundedItems: true,
      workRevision: data?.revision,
      itemTitles: new Map([...allKnown].map(([s, item]) => [s, item.title])),
      agents: new Map([...facts.keys()].map((id) => [id, id])),
      ...(agentOutcome ? { agentOutcome } : {}),
      refName,
      thread: threadRefs,
      feed: feedRefs,
      // ⚠ A NODE'S INBOX IS ONLY REAL IF THE NODE IS. The user's box and the
      // org's box always exist; a NODE box named after somebody this org has
      // never had (or who was dissolved out of the tree) does not, and the
      // route below would have looked it up, found nothing and returned
      // silently — the live-looking control again, one layer down. The tree
      // this panel was handed is the same tree the canvas routes against, so
      // asking it here is the same question, asked before the click.
      mail: (r) => (r.box !== 'node' ? 'ready'
        : agentOutcome ? agentOutcome(String(r.node ?? ''))
          : facts.has(String(r.node ?? '')) ? 'ready' : 'absent'),
      handles,
    }
  }, [slug, data, allKnown, facts, onOpenMail, agentOutcome, refName, threadRefs, feedRefs])
  const [flash, setFlash] = useState<string | null>(null)
  const rows = useRef(new Map<string, HTMLDivElement>())
  const captureRow = useCallback((id: string, el: HTMLDivElement | null) => {
    if (el) rows.current.set(id, el)
    else rows.current.delete(id)
  }, [])
  // COLLAPSE IS OPT-IN. Everything starts expanded, because a docket that
  // hides work by default is worse than one that is long; the arrow is how
  // you make it shorter. Per-panel, not persisted — it is a reading posture,
  // not org state.
  const [collapsed, setCollapsed] = useState<ReadonlySet<string>>(
    () => new Set<string>())
  // Category folding is separate from the existing per-ticket subtree fold.
  // It is deliberately panel-local and starts empty, so the initial docket is
  // unchanged and no UI posture becomes org data.
  const [collapsedCategories, setCollapsedCategories] = useState<ReadonlySet<string>>(
    () => new Set<string>())
  const toggleFold = useCallback((name: string) => {
    setCollapsed((c) => {
      const next = new Set(c)
      if (!next.delete(name)) next.add(name)
      return next
    })
  }, [])
  const toggleCategoryFold = useCallback((name: string) => {
    setCollapsedCategories((c) => {
      const next = new Set(c)
      if (!next.delete(name)) next.add(name)
      return next
    })
  }, [])

  const goToItem = useCallback(async (id: string) => {
    const owner = navigation.current
    const sequence = ++owner.sequence
    const usable = () => navigation.current === owner && sequence === owner.sequence
    setMissedJump(null)
    try {
      let it = allKnown.get(id)
      const known = new Map(allKnown)
      if (!it) {
        const found = (await getWorkReferences(slug, data?.revision ?? '', [id])).get(id)
        if (!usable()) return
        if (!found) { setMissedJump(id); return }
        it = { ...found, view: 'list' } as unknown as WorkItem
        known.set(id, it)
      }
      // Only the visible parent chain is needed to reveal a collapsed target.
      let parent = it.parent_visible === false ? null : it.parent
      const visited = new Set([id])
      while (parent && !visited.has(parent)) {
        visited.add(parent)
        let row = known.get(parent)
        if (!row) {
          const found = (await getWorkReferences(slug, data?.revision ?? '', [parent])).get(parent)
          if (!usable()) return
          if (!found) break
          row = { ...found, view: 'list' } as unknown as WorkItem
          known.set(parent, row)
        }
        parent = row.parent_visible === false ? null : row.parent
      }
      if (!usable()) return
      if (it.archived) setShowArchived(true)
      else if (it.status === 'backlogged') setShowBacklog(true)
      const line = ancestorsOf([...known.values()], id)
      setCollapsed(c => {
        if (!line.some(a => c.has(a))) return c
        const next = new Set(c)
        for (const a of line) next.delete(a)
        return next
      })
      setCollapsedCategories(c => c.size ? new Set<string>() : c)
      setLocated({ slug, item: it })
      setSel({ slug, id })
      setFlash(id)
    } catch (error) {
      if (usable()) toast([`Could not open ${id}: ${error instanceof Error ? error.message : String(error)}`])
    }
  }, [allKnown, slug, data?.revision, toast])

  /** a canonical reference clicked. ONLY the kinds `refWorld.handles` admits
   *  can arrive here — anything else was rendered inert and never became a
   *  button — but the switch is exhaustive anyway, because a silent no-op is
   *  how a control ends up looking live and doing nothing.
   *
   *  ⚠ THE `mail` ARM IS GUARDED BY THE SAME CALLBACK THAT PUT `mail` IN
   *  `handles`, so the two cannot disagree: no callback, no chip, no arm. */
  const linkChat = useAgentLinkChat()
  const openRef = useCallback((r: ResolvedRef) => {
    if (r.ref.kind === 'item') goToItem(r.ref.id)
    // an agent with a user audience: its chat, as every agent link (reflinks.tsx `agentChat`)
    else if (r.ref.kind === 'agent') { if (!agentChat(r, slug, linkChat)) onFocusAgent?.(r.ref.id) }
    // Already in a popped-out window? Surface THAT one. The docket's reader is
    // a second reader surface beside the canvas's, so without this a document
    // the canvas already has in a window gets a duplicate window here — see
    // `openDocView` in OrgCanvas.tsx for the whole rule.
    else if (r.ref.kind === 'doc') {
      if (onOpenDoc) onOpenDoc(r.ref.id)
      else if (!revealDetachedDocument(slug, r.ref.id)) setDocView(r.ref.id)
    }
    else if (r.ref.kind === 'mail') onOpenMail?.(r.ref)
    else if (r.ref.kind === 'app' || r.ref.kind === 'panel') openAppRef(slug, r.ref)
    else if (r.ref.kind === 'thread') openThreadRef(r.ref)
    else if (r.ref.kind === 'feed') openResolvedFeed(slug, r)
  }, [goToItem, onFocusAgent, onOpenMail, onOpenDoc, slug, linkChat])

  // the flash is a hint, not a state: it clears itself and never survives to
  // confuse the next visit
  useEffect(() => {
    if (!flash) return
    const t = window.setTimeout(() => setFlash(null), 1800)
    return () => window.clearTimeout(t)
  }, [flash])

  // scroll AFTER the render that created the row — a freshly revealed group's
  // rows do not exist at the moment the link is clicked. `scrollIntoView` is
  // absent in jsdom and in older engines, hence the guard rather than a call.
  useEffect(() => {
    if (!flash) return
    const el = rows.current.get(flash)
    el?.scrollIntoView?.({ block: 'nearest' })
  }, [flash, sections])

  // ⚠ A JUMP WAITS FOR ITS ITEM, then is consumed once. The panel mounts
  // before the first poll answers, so acting immediately would silently do
  // nothing. A name this org does not have is discarded rather than held —
  // it may be unreadable to this viewer, or gone.
  //
  // ⚠ "ONCE" IS ENFORCED HERE, not by the parent clearing the prop: the deps
  // change identity on every poll, so a check on `jumpTo` alone re-fires and
  // drags the selection back each time the user moves it.
  //
  // ⚠ AND A JUMP THAT LANDS ON NOTHING SAYS SO. Discarding it silently left
  // the panel open on "select an item to view it" — the same thing it shows
  // when nobody clicked anything, so a reference to an item this viewer
  // cannot see was indistinguishable from a misclick. Naming the id is safe
  // here in a way naming a mail's subject is not: the id is what the reader
  // just clicked, so it discloses nothing they did not already have.
  // ⚠ THE LATCH IS ON THE REQUEST, NOT ON THE TARGET. Comparing ids alone
  // meant a second deliberate click on the same reference — after the reader
  // had selected something else — was refused as already handled, forever.
  // The latch still exists, because without it every poll re-runs the jump and
  // drags the reader back to a row they had moved away from.
  const doneJump = useRef<string | null>(null)
  const [missedJump, setMissedJump] = useState<string | null>(null)
  useEffect(() => {
    const key = slug + ':' + jumpKey(jumpTo, jumpSeq)
    if (!jumpTo || !data || doneJump.current === key) return
    doneJump.current = key
    void goToItem(jumpTo)
    onJumpHandled?.()
  }, [jumpTo, jumpSeq, data, allKnown, goToItem, onJumpHandled])

  const onDismiss = useCallback((item: WorkItem) => {
    if (!item.manual_attention) return
    dismissAttention(slug, { slug: item.slug, manual_attention: item.manual_attention,
      attention_sources: item.attention_sources })
      .then(() => {
        toast([`dismissed the attention flag on “${item.title}”`])
        setBump((n) => n + 1)
      })
      // 409 (stale set_rev / already cleared) surfaces as an ordinary thrown
      // Error via req() — never a silent no-op or override
      .catch((e: Error) => toast([`error: ${e.message}`]))
  }, [slug, toast])

  const pickGroup = (m: DocketGroupMode) => { setGroupMode(m); writeGroupMode(m) }
  const pickSort = (m: DocketSortMode) => { setSortMode(m); writeSortMode(m) }
  const windowSections = useMemo(() => sections.map(section => ({ ...section,
    rows: nestRows(section.items, searching ? NO_FOLD : collapsed),
    folded: Boolean(section.heading && !searching && collapsedCategories.has(section.key)),
  })), [sections, searching, collapsed, collapsedCategories])
  const steps = usePanelSteps(windowSections.filter(section => !section.folded)
    .flatMap(section => section.rows.map(row => row.item.slug)), selId, setSelId, '.docket-row')
  const rowWindow = useDocketWindow(windowSections, steps.reveal ?? flash)
  // a page too short to scroll reads on (loadmore.ts useCheckWhenShort; USER 2026-12-04 "check that this isnt broken anywhere else")
  const listBox = useRef<HTMLDivElement | null>(null)
  const listRef = useCallback((el: HTMLDivElement | null) => { listBox.current = el; rowWindow.ref(el) }, [rowWindow.ref])
  const pageOn = (box: HTMLElement) => { if (box.clientHeight > 0 && box.scrollHeight - box.scrollTop - box.clientHeight < 160) work.paging.loadMore() }
  useCheckWhenShort(listBox, work.paging.more ? String(work.paging.loaded) : null, pageOn)
  const ageTick = Math.floor(Date.now() / 60_000)

  /** The FIRST ROW ACTUALLY ON SCREEN — what Enter in the search box opens.
   *
   *  ⚠ IT IS NOT `sections[0].items[0]`. Nesting can promote a parent above a
   *  child that sorted ahead of it, so the first row of the list and the first
   *  item of the array are not always the same ticket, and Enter has to open
   *  the one the reader is looking at. Re-running `nestRows` on the FIRST
   *  section only mirrors the render exactly for the price of one section. */
  const firstRow = useMemo(() => {
    const first = sections[0]
    if (!first) return null
    return nestRows(first.items, searching ? NO_FOLD : collapsed)[0]?.item.slug
      ?? null
  }, [sections, searching, collapsed])

  // USER 2026-10-23: priority, scoped memory, then first shown ticket.
  // Explicit navigation and deliberate selects/clears already advance this
  // sequence, so neither a delayed load nor a later poll can steal their place.
  // Use the rendered nesting/folds and enabled sections, skipping headers.
  useEffect(() => {
    if (!data || work.status.loading || navigation.current.sequence !== 0
        || jumpTo || selId) return
    const candidates=windowSections.flatMap(section=>section.rows.map(row=>row.item))
    const id=resume !== undefined ? (candidates.some(row=>row.slug===resume) ? resume : null)
      : openingWork(candidates,lastReaderItem(selectionScope),flaggedForUser)
    ++navigation.current.sequence // consume even an empty initial list
    if (id) { setCollapsedCategories(new Set()); setSelId(id) }
  }, [slug, data, work.status.loading, windowSections, jumpTo, selId, setSelId])

  const onSearchKey = useCallback((e: ReactKeyboardEvent<HTMLInputElement>) => {
    // ⚠ ESCAPE IS HANDLED TWICE, AND BOTH ARE NEEDED. `escClose` catches it for
    // a CENTRED docket, where `useEsc` wins the event on window before React
    // sees it; this arm catches it for a PINNED or DETACHED one, which
    // deliberately registers no modal Escape at all. Whichever fires first
    // clears the query, and the other then finds an empty box and stands down.
    if (e.key === 'Escape') {
      if (!query) return                 // nothing to clear — let the panel act
      e.preventDefault(); e.stopPropagation()
      clearSearch()
    } else if (e.key === 'Enter') {
      // Enter opens the top result without making the reader leave the box, so
      // refining the query and reading the hit are the same gesture.
      e.preventDefault()
      if (firstRow) setSelId(firstRow)
    }
  }, [query, clearSearch, firstRow, setSelId])

  return (
    <ForegroundViewContext.Provider value={tree?.foreground}>
    <PinFrame kind="docket" title="Work docket" restore={{selection:selId ?? ''}} panel="settings wide docket-modal"
      close={close} onEsc={escClose}>
        {/* One mounted set of controls: inline when wide, disclosed when narrow. */}
        <div className="gallery-head docket-head" onKeyDown={e => {
          // Pinned and detached frames deliberately do not register modal Escape.
          if (e.key === 'Escape' && !e.defaultPrevented && optionsOpen
            && optionsToggle.current?.getClientRects().length) {
            e.preventDefault(); e.stopPropagation(); setOptionsOpen(false); optionsToggle.current.focus()
          }
        }}>
          {/* THE SEARCH sits OUTSIDE `.docket-options` deliberately. Narrowing
              a long list is the reason this panel is hard to read in the first
              place, so it must not be one more thing behind the sliders
              disclosure — arrangement and sort are a posture you set once, a
              query is something you type now.
              ⚠ `role="search"` NAMES THE LANDMARK and the input carries its own
              `aria-label`, because the box has no visible <label>: the
              placeholder is not a label (it disappears once anything is typed). */}
          <DocketControlBar idBase="docket"
            heading={<h3><DocketIcon fontSize="inherit" /> Work docket</h3>}
            search={{ searchId, query, setQuery, boxRef: searchBox, onKeyDown: onSearchKey,
              onClear: clearSearch, count: searching ? `${work.paging.total} match` : '' }}
            disclosure={{ open: optionsOpen, setOpen: setOptionsOpen, toggleRef: optionsToggle }}
            showArchived={showArchived} archivedCount={archivedCount}
            onShowArchived={(show) => { if (show) beginOpen('archive', slug); setShowArchived(show) }}
            showBacklog={showBacklog} backlogCount={backlogCount} onShowBacklog={setShowBacklog}
            groupMode={groupMode} onGroup={pickGroup} sortMode={sortMode} onSort={pickSort} />
        </div>
        {work.status.loading && data && <div role="status" className="dim">Loading docket…</div>}
        {data && <div className="hint" role="status">{work.paging.loaded} of {work.paging.total} tickets loaded
          {work.paging.more && <button type="button" disabled={work.paging.loadingMore} onClick={work.paging.loadMore}>
            {work.paging.loadingMore ? 'Loading…' : 'Load more'}</button>}</div>}
        {work.status.failed && <div role="status" className="dim">Could not refresh docket: {work.status.error}</div>}
        <div className="mailpane">
          {!data && !cur
            ? <div className="dim pad">loading…</div>
            : rowCount === 0 && !cur && !missedJump
              // ⚠ "NOTHING MATCHED" IS NOT "NOTHING EXISTS". Left as the one
              // message, a query that found nothing would claim the org has no
              // work at all — and the reader would have no way to tell that
              // their own three characters were the cause.
              ? searching
                ? <div className="dim pad docket-nomatch">
                    no items match “{query}”
                    {(!showBacklog || !showArchived) && (
                      <> — backlogged and archived work is searched only when
                        its box is ticked</>
                    )}
                  </div>
                : <div className="dim pad">no work items yet</div>
              : (
                <div className="mailer" tabIndex={-1} ref={steps.rootRef} onKeyDown={steps.onKeyDown} onContextMenu={steps.onContextMenu}>
                  <div className="mailer-list" ref={listRef} onScroll={e => {
                    rowWindow.onScroll()
                    pageOn(e.currentTarget)
                  }}>
                    {rowWindow.before > 0 && <div aria-hidden="true" style={{ height: rowWindow.before }} />}
                    {rowWindow.windows.map((s) => {
                      // ⚠ A SEARCH RENDERS THROUGH BOTH FOLDS, WITHOUT CLEARING
                      // EITHER. A query that finds a row and then refuses to
                      // show it because a heading or an ancestor happens to be
                      // collapsed is simply broken — and `goToItem` already
                      // takes the same view, clearing every category fold to
                      // reveal a jump target. The difference is that this only
                      // BYPASSES them for the duration of the query: neither
                      // `collapsed` nor `collapsedCategories` is written, so
                      // clearing the box puts every fold back exactly as the
                      // reader left it.
                      const categoryFolded = Boolean(
                        s.heading && !searching && collapsedCategories.has(s.key))
                      const rowsId = `${categoryId}-${s.key}-rows`
                      const categoryName = s.agent ? `${s.agent} category` : `${s.heading}`
                      return (
                        <div key={s.key}
                          className={'docket-section' + (s.tone ? ' tone-' + s.tone : '')}>
                          {s.heading && (
                            <div className="docket-group-head" data-docket-measure={'head:' + s.key}>
                              {/* an agent's head IS that agent; a status, the
                                  backlog, the archive and `Unassigned` are
                                  words and stay plain spans */}
                              {s.agent
                                ? <GroupAgentHead agent={s.agent} items={s.items}
                                    facts={facts} onFocusAgent={onFocusAgent}
                                    close={navClose} />
                                : <span>{s.heading}</span>}
                              {/* ⚠ DISABLED WHILE A QUERY IS ACTIVE, exactly as
                                  the row's own arrow is. `categoryFolded` is
                                  already forced false above, so this control
                                  could not change a single rendered row —
                                  but left enabled it would still call
                                  `toggleCategoryFold` and quietly rewrite the
                                  fold the reader gets back when they clear the
                                  box, which is the restore guarantee this
                                  whole feature turns on (coordinator review of
                                  7f265fc). Appearing to do nothing while
                                  silently changing hidden state is worse than
                                  either doing something or refusing. */}
                              <button type="button" className="docket-category-toggle"
                                disabled={searching}
                                title={searching
                                  ? `showing every match in ${categoryName} while a `
                                    + 'search is active — clear the search to fold again'
                                  : `${categoryFolded ? 'expand' : 'collapse'} ${categoryName}`}
                                aria-label={`${categoryFolded ? 'Expand' : 'Collapse'} ${categoryName}`}
                                aria-expanded={!categoryFolded} aria-controls={rowsId}
                                onClick={() => toggleCategoryFold(s.key)}>
                                <span aria-hidden="true">{categoryFolded ? '\u25b6' : '\u25bc'}</span>
                              </button>
                              <span className="dim docket-group-n">{s.items.length}</span>
                            </div>
                          )}
                          <div id={s.heading ? rowsId : undefined}
                            className="docket-category-rows" hidden={categoryFolded}>
                            {s.before > 0 && <div aria-hidden="true" style={{ height: s.before }} />}
                            {s.visibleRows.map((row) => (
                              <DocketRow key={row.item.slug} item={row.item}
                                ageMode={sortMode} ageTick={ageTick} org={slug} toast={toast}
                                selected={row.item.slug === selId}
                                depth={row.depth} kids={row.kids}
                                // ⚠ THE ARROW DESCRIBES WHAT IS ON SCREEN, not
                                // what the fold set holds. While a query is
                                // active every subtree is drawn regardless, so
                                // a caret still claiming `aria-expanded=false`
                                // would be telling a screen reader the exact
                                // opposite of what is rendered.
                                folded={!searching && collapsed.has(row.item.slug)}
                                foldLocked={searching}
                                onFold={toggleFold}
                                onClick={pickRow}
                                onDismiss={onDismiss} facts={facts}
                                onFocusAgent={onFocusAgent} close={navClose}
                                flash={row.item.slug === flash}
                                rowRef={captureRow} />
                            ))}
                            {s.after > 0 && <div aria-hidden="true" style={{ height: s.after }} />}
                          </div>
                        </div>
                      )
                    })}
                    {rowWindow.after > 0 && <div aria-hidden="true" style={{ height: rowWindow.after }} />}
                  </div>
                  <div className="mailer-read">
                    {cur
                      ? <DocketPane key={slug + ":" + cur.slug} slug={slug} item={cur} toast={toast}
                          asksById={asksById} onDismiss={onDismiss}
                          close={navClose} onFocusAgent={onFocusAgent} facts={facts}
                          refIndex={refIndex} onGoToItem={goToItem}
                          refWorld={refWorld} onOpenRef={openRef}
                          refresh={() => setBump((n) => n + 1)} />
                      : missedJump
                        ? <div className="pad mailer-none docket-nojump">
                            <b>{missedJump}</b> is not an item in this org, or
                            it is not one you can see.
                          </div>
                        : <div className="dim pad mailer-none">select an item to view it</div>}
                  </div>
                </div>
              )}
        </div>
        <div className="docket-foot dim">Done items archive after 1 hour without an update.</div>
    </PinFrame>
    {/* ⚠ A SIBLING, NOT A CHILD. Nested inside the docket's own `.overlay`,
        a click on the reader's backdrop would bubble into the docket's
        backdrop handler and close BOTH. As siblings the reader is simply the
        later element at the same z-index, so it paints on top and keeps its
        clicks to itself. */}
    {docView && (
      // `pinKind` is its OWN pin identity: the canvas can have a reader open
      // at the same time as this one, and one identity would make them one
      // window — same rect, same z, neither movable apart from the other.
      <DocReader pinKind="doc-docket" slug={slug} docId={docView} toast={toast}
        close={() => setDocView(null)}
        // ⚠ THE READER CLOSES BEFORE ITS REFERENCE OPENS, except when the
        // destination IS another document. The item and the agent live
        // BEHIND this overlay, so following one without closing would look
        // like the click did nothing — the same reason every other
        // cross-panel jump in this file closes what it is leaving.
        refs={{ world: refWorld, onOpen: (r) => {
          if (r.ref.kind !== 'doc') setDocView(null)
          openRef(r)
        } }} />
    )}
    </ForegroundViewContext.Provider>
  )
}

/** The items ONE agent is answerable for: everything assigned to it, plus
 *  everything it was named to REVIEW (user 2026-09-05: "reviewer desk docket
 *  must expose reviews even if not owner").
 *
 *  ⚠ MATCHED BY NAME, AT ANY GENERATION. An item assigned to `worker` before
 *  a cheap compaction is still `worker`'s work; the generation is what the
 *  row's model chip reasons about, never what decides whose work this is.
 *
 *  Exported and pure so the desk's header chip counts EXACTLY the rows the tab
 *  will show — a chip counting one set beside a list showing another is the
 *  plausible-and-wrong surface this codebase keeps refusing. */
export function agentItems(data: {
  items?: WorkItem[]; archived?: WorkItem[]; backlogged?: WorkItem[]
} | null | undefined, nid: string, includeArchived = false): WorkItem[] | null {
  if (!data) return null
  return [...(data.items ?? []), ...(data.backlogged ?? []),
          ...(includeArchived ? (data.archived ?? []) : [])]
    .filter((it) => it.owner?.node === nid || it.reviewer?.node === nid)
}

/** ONE AGENT'S WHOLE TEAM — that agent and every descendant of it, at any
 *  depth, as THE VIEWER'S OWN TREE reports them right now.
 *
 *  ⚠ THE VIEWER'S TREE IS THE AUTHORITY, and that is the entire permission
 *  story of the team docket. The payload the canvas renders has already been
 *  narrowed by the backend to the agents this viewer may see, so a branch the
 *  viewer cannot see contributes no ids here and its work can never surface in
 *  a team view. The filter NARROWS what is already visible; there is no path
 *  by which it widens it.
 *
 *  ⚠ AND AN UNKNOWN ROOT IS A TEAM OF ONE, never the whole org. When the tree
 *  does not hold `rootId` — pruned, mid-refresh, or simply not visible — the
 *  answer is the bare `{rootId}`. Both other answers are worse: an empty set
 *  makes an agent that plainly owns work look like it owns none, and a
 *  "match everything" answer turns the team docket into the full docket, which
 *  is the one thing the ticket says it must never fall back to.
 *
 *  ⚠ READ FRESH, NEVER CACHED. Membership is recomputed from whatever tree the
 *  caller is holding, so a reparent or a hire shows up on the next refresh
 *  without anyone invalidating anything. */
export interface TeamTreeNode {
  id: string
  parent?: string | null
  children?: readonly TeamTreeNode[]
}

export function teamNodeIds(roots: readonly TeamTreeNode[] | undefined,
                            rootId: string): Set<string> {
  const ids = new Set<string>([rootId])
  const byParent = new Map<string, TeamTreeNode[]>()
  const index = (nodes?: readonly TeamTreeNode[]) => {
    for (const n of nodes ?? []) {
      if (n.parent) {
        const list = byParent.get(n.parent) ?? []
        list.push(n)
        byParent.set(n.parent, list)
      }
      index(n.children)
    }
  }
  index(roots)
  const collect = (n: TeamTreeNode) => {
    if (n.id) ids.add(n.id)
    for (const c of n.children ?? []) if (!ids.has(c.id)) collect(c)
    for (const c of byParent.get(n.id) ?? []) if (!ids.has(c.id)) collect(c)
  }
  const find = (nodes?: readonly TeamTreeNode[]): boolean => {
    for (const n of nodes ?? []) {
      if (n.id === rootId) { collect(n); return true }
      if (find(n.children)) return true
    }
    return false
  }
  find(roots)
  return ids
}

/** The items ONE TEAM is answerable for: everything whose CURRENT ASSIGNED
 *  OWNER is the team root or any of its descendants.
 *
 *  ⚠ OWNERSHIP ONLY — deliberately narrower than `agentItems`, which also
 *  hands an agent the items it was named to REVIEW. The ticket is explicit
 *  that membership is the assigned owner and that anything "assigned outside
 *  that subtree" is excluded, so an item somebody else owns does not join this
 *  team's docket because a team member happens to be checking it. Its reviewer
 *  still sees it on their own desk docket, where that rule lives.
 *
 *  ⚠ MATCHED BY NAME, AT ANY GENERATION, exactly as `agentItems` matches: an
 *  item assigned to `worker` before a cheap compaction is still `worker`'s
 *  work, and the generation is what the row's model chip reasons about, never
 *  what decides whose work this is.
 *
 *  Pure, so the membership rule can be tested without mounting anything. */
export function teamItems(data: {
  items?: WorkItem[]; archived?: WorkItem[]; backlogged?: WorkItem[]
} | null | undefined, rootId: string, roots?: readonly TeamTreeNode[],
  includeArchived = false): WorkItem[] | null {
  if (!data) return null
  const team = teamNodeIds(roots, rootId)
  return [...(data.items ?? []), ...(data.backlogged ?? []),
          ...(includeArchived ? (data.archived ?? []) : [])]
    .filter((it) => !!it.owner?.node && team.has(it.owner.node))
}

const NON_ACTIONABLE_BADGE_STATUSES = new Set([
  'done', 'archived', 'dropped', 'superseded', 'backlogged', 'blocked',
])

/** The desk header's badge is narrower than the desk tab's contents. The tab
 * remains answerable work (including reviewer-only and blocked rows), while
 * the badge is the number of actionable tickets currently OWNED by this desk.
 * `owner_current` is backend-authoritative: matching a node name alone is not
 * enough when a row records a stale historical assignment to that same name.
 * Keep this pure so the badge contract can be tested without mounting the
 * whole desk. */
export function actionableAssignedCount(data: {
  items?: WorkItem[]; archived?: WorkItem[]; backlogged?: WorkItem[]
} | null | undefined, nid: string): number {
  return agentItems(data, nid, true)?.filter((item) =>
    item.owner?.node === nid && item.owner_current === true && !item.archived
      && !NON_ACTIONABLE_BADGE_STATUSES.has(item.status)
      && !item.superseded_by).length ?? 0
}

/** A PROJECT desk's docket badge: the agent badge's rule over the items its
 *  docket lists (`teamItems`, the tickets owned by agents under it, user
 *  2026-10-17 22:21Z) — actionable tickets currently owned, never the done,
 *  blocked, backlogged or archived rows the tab also shows. It counts the
 *  rows the poll has loaded (the first page of open items). */
export function actionableTeamCount(items: readonly WorkItem[] | null | undefined): number {
  return (items ?? []).filter((item) =>
    !!item.owner?.node && item.owner_current === true && !item.archived
      && !NON_ACTIONABLE_BADGE_STATUSES.has(item.status)
      && !item.superseded_by).length
}

/** THE AGENT'S OWN DOCKET — the desk tab (user ruling 2026-09-05 21:07: the
 *  Progress tab's contents are replaced entirely by the items assigned to this
 *  agent).
 *
 *  IT IS THE SAME DOCKET, FILTERED. Every row, every detail pane, the status
 *  vocabulary, the nesting, the reply box and the attention handling are the
 *  modal's own components called with a shorter list — so a rule added to the
 *  docket (a new status, a new column, a new pointer) appears here without
 *  anyone remembering to copy it, and the two can never disagree about what an
 *  item looks like. `docket-modal` rides the wrapper for exactly that reason:
 *  the row styling is scoped to that class, and reusing the class is what
 *  "reuse the layout" means here. It is not inside a modal, and does not
 *  pretend to be — no header, no filter checkboxes, no grouping control.
 *
 *  THE FILTER IS ASSIGNMENT, at ANY generation of the name. An item assigned
 *  to `worker` before a cheap compaction is still assigned to `worker`; the
 *  generation is what the row's chip reasons about, never what decides whether
 *  the work is yours. */
export function AgentDocketView({ slug, nid, mine, facts, toast, onFocusAgent,
  onChanged, showArchived = false, onShowArchived = () => {}, refs,
  emptyText, onShowBacklog, references, boundedReferences = false, workRevision, paging,
  team, onTeam, continuedSelection, onShown }: {
  slug: string
  nid: string
  /** this agent's items, already selected by `agentItems` — null while the
   *  desk's first poll is in flight. The DESK owns the poll, so the header
   *  chip and this tab count the same rows and there is one request, not two. */
  mine: WorkItem[] | null
  paging?: import('../workpages').WorkPaging
  facts: Map<string, NodeFacts>
  toast: ToastFn
  onFocusAgent?: (agentId: string) => void
  /** ask the desk to refetch — a dismissal changes the server's copy */
  onChanged?: () => void
  showArchived?: boolean
  onShowArchived?: (show: boolean) => void
  onShowBacklog?: (show: boolean) => void
  references?: WorkItemsPayload['references']
  boundedReferences?: boolean
  workRevision?: string
  team?: boolean
  onTeam?: (team: boolean) => void
  continuedSelection?: string
  onShown?: (id: string | null) => void
  /** THE DESK'S OWN REFERENCE WIRING, passed down whole rather than rebuilt.
   *  Required, not optional: a fallback world here would be a second answer to
   *  the same question on the same desk, and the two would drift. */
  refs: RefRoutes
  /** WHAT AN EMPTY LIST MEANS HERE, when the default sentence would be wrong.
   *  The default speaks for the one filter this view was written for — the
   *  items assigned to `nid` — and the team docket narrows by a DIFFERENT rule
   *  (that agent's whole subtree), so an empty team saying "nothing is
   *  assigned to team-lead" would describe a filter this view is not running.
   *  The empty BRANCH is otherwise untouched: an empty list still says so in
   *  place, and never falls back to showing rows the filter excluded. */
  emptyText?: ReactNode
}) {
  const controlsId = useId()
  const [showBacklog, setShowBacklog] = useState(false)
  useEffect(() => { onShowBacklog?.(showBacklog) }, [showBacklog, onShowBacklog])
  const [sortMode, setSortMode] = useState<DocketSortMode>(readSortMode)
  const [groupMode, setGroupMode] = useState<DocketGroupMode>(readGroupMode)
  const [selection, setSelection] = useState<{ scope: string; id: string } | null>(null)
  const selectionScope = readerScope('work',slug,nid,!!team)
  const opening = useRef({ scope: selectionScope, consumed: false })
  if (opening.current.scope !== selectionScope) opening.current = { scope: selectionScope, consumed: false }
  const selId = selection?.scope === selectionScope ? selection.id : null
  const setSelId = useCallback((id: string | null) => {
    // Every explicit selection, including a clear or an item reference, wins
    // over a delayed initial load. Polls and filter changes never re-arm it.
    opening.current.consumed = true
    setSelection(id ? { scope: selectionScope, id } : null)
  }, [selectionScope])
  const [collapsed, setCollapsed] = useState<ReadonlySet<string>>(
    () => new Set<string>())
  const [collapsedCategories, setCollapsedCategories] = useState<ReadonlySet<string>>(
    () => new Set<string>())
  const rows = mine ?? EMPTY_ITEMS
  const searchId = useId()
  const [query, setQuery] = useState('')
  const searchBox = useRef<HTMLInputElement>(null)
  const clearSearch = useCallback(() => { setQuery(''); searchBox.current?.focus() }, [])
  const hay = useMemo(makeHaystack, [])
  const terms = useMemo(() => queryTerms(query), [query])
  const searching = terms.length > 0
  const shownRows = useMemo(() => filterItems(rows, terms, hay), [rows, terms, hay])
  const sections = useMemo(() => buildSections(groupMode,
    sortItems(shownRows.filter(it => !it.archived && it.status !== 'backlogged'), sortMode),
    showBacklog ? sortItems(shownRows.filter(it => !it.archived && it.status === 'backlogged'), sortMode) : [],
    showArchived ? sortItems(shownRows.filter(it => it.archived), sortMode) : [],
    it => it.owner?.node ?? UNASSIGNED), [groupMode, shownRows, sortMode, showBacklog, showArchived])
  const rowCount = sections.reduce((n, s) => n + s.items.length, 0)
  const searchableCount = rows.filter(it => it.archived ? showArchived
    : it.status === 'backlogged' ? showBacklog : true).length
  const firstRow = sections[0] ? nestRows(sections[0].items, searching ? NO_FOLD : new Set<string>())[0]?.item.slug : undefined
  const byName = useMemo(
    () => new Map(rows.map((it) => [it.slug, it])), [rows])
  const refIndex = useMemo(
    () => buildMentionIndex([...(references ?? []), ...byName.values()],
                            [...facts].map(([id, f]) => [id, f.tier] as const)),
    [byName, facts, references])
  const hiddenSelection = references?.find(it => it.slug === selId)
  useEffect(() => { if (selId && byName.has(selId)) rememberReaderItem(selectionScope,selId); onShown?.(selId) },[selectionScope,selId,byName,onShown])
  const cur = useSelectedWork(selectionScope, selId, byName.get(selId ?? '') ?? (hiddenSelection
    ? { ...hiddenSelection, view: 'list' } as unknown as WorkItem : undefined), showArchived, showBacklog)
  /** THE DESK'S WORLD, WITH EXACTLY ONE ROUTE TAKEN OVER.
   *
   *  ⚠ THIS TAB USED TO BUILD ITS OWN NARROW WORLD (`handles` = item + agent),
   *  and the comment that justified it was wrong twice over. It said the tab
   *  has no document reader and no mailbox, so `doc` and `mail` had nothing
   *  behind them — but the desk builds routes for BOTH (`deskRoutes` in
   *  desk.tsx) and already renders its own message bodies against them, so one
   *  desk answered the same `@doc:`/`@mail:` token two ways: a live control in
   *  the chat, inert text in this tab. The capability was one prop away the
   *  whole time. It also judged `items` against this agent's own rows alone,
   *  which reported a real item somebody else owns as `absent` — "no docket
   *  item named X in this org" — a statement about the DATA caused by a limit
   *  of the PANEL, which is the exact mistake `RefWorld` warns about.
   *
   *  So the world is the desk's, unchanged, and only the ITEM CLICK is
   *  overridden below. `items` stays the desk's `undefined` ("do not judge —
   *  the destination will"), `destination` stays the desk's own (a bare desk
   *  is nobody's destination and its names must still navigate), and `handles`
   *  gains `item` because this tab can always open one: its own rows itself,
   *  anything else through the desk's work route. */
  const refWorld = useMemo<RefWorld>(() => ({
    ...refs.world,
    boundedItems: boundedReferences || refs.world.boundedItems,
    workRevision: workRevision ?? refs.world.workRevision,
    itemTitles: new Map([...(refs.world.itemTitles ?? []),
      ...(references ?? []).map(it => [it.slug, it.title] as const),
      ...rows.map(it => [it.slug, it.title] as const)]),
    handles: refs.world.handles
      ? new Set<RefKind>([...refs.world.handles, 'item'])
      : undefined,
  }), [refs.world, mine, references, boundedReferences, workRevision])
  /** An item this tab HOLDS selects in place — the row is right there, and
   *  navigating the whole canvas to the Work panel to show a row already on
   *  screen is the surprising behaviour. Anything else is the desk's, which is
   *  where `doc`, `mail`, `agent` and a foreign or unheld item all go.
   *
   *  ⚠ THE ORG IS CHECKED BEFORE THE MAP. Two orgs can hold the same slug, and
   *  `byName` is keyed by slug alone, so a token from elsewhere that happened
   *  to match would select a DIFFERENT item and look like it had worked.
   *  `resolveRef` already renders such a token `foreign`, but a click can still
   *  arrive from a keyboard or an older chip, so the refusal lives here too. */
  const openRef = useCallback((r: ResolvedRef) => {
    if (r.ref.kind === 'item' && r.ref.org === slug && byName.has(r.ref.id)) {
      setSelId(r.ref.id)
      return
    }
    refs.onOpen(r)
  }, [refs, slug, byName])
  const toggleFold = useCallback((name: string) => {
    setCollapsed((c) => {
      const next = new Set(c)
      if (!next.delete(name)) next.add(name)
      return next
    })
  }, [])
  const toggleCategoryFold = useCallback((name: string) => {
    setCollapsedCategories((c) => {
      const next = new Set(c)
      if (!next.delete(name)) next.add(name)
      return next
    })
  }, [])
  const onDismiss = useCallback((item: WorkItem) => {
    if (!item.manual_attention) return
    dismissAttention(slug, { slug: item.slug, manual_attention: item.manual_attention,
      attention_sources: item.attention_sources })
      .then(() => {
        toast([`dismissed the attention flag on “${item.title}”`])
        onChanged?.()
      })
      .catch((e: Error) => toast([`error: ${e.message}`]))
  }, [slug, toast, onChanged])
  const pickRow = (id: string) => setSelId(selId === id ? null : id)
  const windowSections = useMemo(() => sections.map(section => ({ ...section,
    rows: nestRows(section.items, searching ? NO_FOLD : collapsed),
    folded: Boolean(section.heading && !searching && collapsedCategories.has(section.key)),
  })), [sections, searching, collapsed, collapsedCategories])
  const steps = usePanelSteps(windowSections.filter(section => !section.folded)
    .flatMap(section => section.rows.map(row => row.item.slug)), selId, setSelId, '.docket-row')
  const rowWindow = useDocketWindow(windowSections, selId)
  // a page too short to scroll reads on (loadmore.ts useCheckWhenShort; USER 2026-12-04 "check that this isnt broken anywhere else")
  const listBox = useRef<HTMLDivElement | null>(null)
  const listRef = useCallback((el: HTMLDivElement | null) => { listBox.current = el; rowWindow.ref(el) }, [rowWindow.ref])
  const pageOn = (box: HTMLElement) => { if (box.clientHeight > 0 && box.scrollHeight - box.scrollTop - box.clientHeight < 160) paging?.loadMore() }
  useCheckWhenShort(listBox, paging?.more ? String(paging.loaded) : null, pageOn)
  useEffect(() => {
    if (mine === null || opening.current.consumed) return
    opening.current.consumed = true // an empty first load also consumes opening
    if (selId) return
    const candidates=windowSections.flatMap(section=>section.rows.map(row=>row.item))
    const id=continuedSelection !== undefined ? (candidates.some(row=>row.slug===continuedSelection) ? continuedSelection : null)
      : openingWork(candidates,lastReaderItem(selectionScope),flaggedForUser)
    if(id) { setCollapsedCategories(new Set()); setSelId(id) }
  }, [selectionScope, mine, windowSections, selId, setSelId])
  useEffect(() => { paging?.setFilter?.({ query, sort: sortMode }) }, [query, sortMode, paging?.setFilter])
  const onSearchKey = (e: ReactKeyboardEvent<HTMLInputElement>) => {
    if (e.key === 'Escape') {
      if (!query) return
      e.preventDefault(); e.stopPropagation(); clearSearch()
    } else if (e.key === 'Enter') {
      e.preventDefault()
      if (firstRow) setSelId(firstRow)
    }
  }
  const ageTick = Math.floor(Date.now() / 60_000)
  return (
    <div className="msgs docket-modal docket-agent">
      <div className="docket-head">
        <DocketControlBar idBase={controlsId}
          search={{ searchId, query, setQuery, boxRef: searchBox, onKeyDown: onSearchKey, onClear: clearSearch,
            count: searching ? (paging ? `${paging.total} match` : `${rowCount} of ${searchableCount} match`) : '' }}
          team={team} onTeam={onTeam}
          showArchived={showArchived} onShowArchived={onShowArchived}
          showBacklog={showBacklog} onShowBacklog={setShowBacklog}
          groupMode={groupMode} onGroup={mode => { setGroupMode(mode); writeGroupMode(mode) }}
          sortMode={sortMode} onSort={mode => { setSortMode(mode); writeSortMode(mode) }} />
      </div>
      {paging && <div className="hint" role="status">{paging.loaded} of {paging.total} tickets loaded
        {paging.more && <button type="button" disabled={paging.loadingMore} onClick={paging.loadMore}>
          {paging.loadingMore ? 'Loading…' : 'Load more'}</button>}</div>}
      {mine === null && !cur
        ? <div className="dim pad">loading…</div>
        : sections.length === 0 && !cur
          ? searching
            ? <div className="dim pad docket-nomatch">no items match “{query}”</div>
            : <div className="dim pad">
              {emptyText ?? (team ? <>
                no docket items are assigned to {nid} or to any agent below it —
                this team has nothing on the docket
              </> : <>
                no docket items are assigned to {nid} — assignment is ownership,
                so this is everything it is responsible for
              </>)}
            </div>
          : (
            <div className="mailer" tabIndex={-1} ref={steps.rootRef} onKeyDown={steps.onKeyDown} onContextMenu={steps.onContextMenu}>
              <div className="mailer-list" ref={listRef} onScroll={e => {
                rowWindow.onScroll()
                pageOn(e.currentTarget)
              }}>
                {rowWindow.before > 0 && <div aria-hidden="true" style={{ height: rowWindow.before }} />}
                {rowWindow.windows.map(section => {
                  const categoryFolded = Boolean(section.heading && !searching && collapsedCategories.has(section.key))
                  const rowsId = `${controlsId}-${section.key}-rows`
                  const categoryName = section.agent ? `${section.agent} category` : `${section.heading}`
                  return (
                    <div key={section.key}
                      className={'docket-section' + (section.tone ? ' tone-' + section.tone : '')}>
                      {section.heading && <div className="docket-group-head" data-docket-measure={'head:' + section.key}>
                        {section.agent
                          ? <GroupAgentHead agent={section.agent} items={section.items}
                              facts={facts} onFocusAgent={onFocusAgent} />
                          : <span>{section.heading}</span>}
                        <button type="button" className="docket-category-toggle"
                          title={`${categoryFolded ? 'expand' : 'collapse'} ${categoryName}`}
                          aria-label={`${categoryFolded ? 'Expand' : 'Collapse'} ${categoryName}`}
                          aria-expanded={!categoryFolded} aria-controls={rowsId}
                          onClick={() => toggleCategoryFold(section.key)}>
                          <span aria-hidden="true">{categoryFolded ? '\u25b6' : '\u25bc'}</span>
                        </button>
                        <span className="dim docket-group-n">{section.items.length}</span>
                      </div>}
                      <div id={section.heading ? rowsId : undefined}
                        className="docket-category-rows" hidden={categoryFolded}>
                        {section.before > 0 && <div aria-hidden="true" style={{ height: section.before }} />}
                        {section.visibleRows.map((row) => (
                          <DocketRow key={row.item.slug} item={row.item}
                            org={slug} toast={toast} ageMode={sortMode} ageTick={ageTick}
                            selected={row.item.slug === selId}
                            depth={row.depth} kids={row.kids}
                            folded={!searching && collapsed.has(row.item.slug)}
                            foldLocked={searching}
                            onFold={toggleFold}
                            onClick={pickRow}
                            onDismiss={onDismiss} facts={facts}
                            onFocusAgent={onFocusAgent} />
                        ))}
                        {section.after > 0 && <div aria-hidden="true" style={{ height: section.after }} />}
                      </div>
                    </div>
                  )
                })}
                {rowWindow.after > 0 && <div aria-hidden="true" style={{ height: rowWindow.after }} />}
              </div>
              <div className="mailer-read">
                {cur
                  ? <DocketPane key={slug + ":" + cur.slug} slug={slug} item={cur} toast={toast}
                      asksById={new Map()} onDismiss={onDismiss}
                      close={() => setSelId(null)} onFocusAgent={onFocusAgent}
                      facts={facts} refIndex={refIndex}
                      onGoToItem={(id) => {
                        if (byName.has(id)) setSelId(id)
                        else refs.onOpen(resolveRef({ kind: 'item', org: slug, id }, refs.world))
                      }}
                      refWorld={refWorld} onOpenRef={openRef}
                      refresh={() => onChanged?.()} />
                  : <div className="dim pad mailer-none">select an item to view it</div>}
              </div>
            </div>
          )}
    </div>
  )
}

export const DocketRow = memo(function DocketRow({ item, selected, onClick, onDismiss, facts, onFocusAgent,
  close, flash, rowRef, depth = 0, kids = 0, folded = false, onFold,
  foldLocked = false, ageMode = 'updated', org, toast }: {
  item: WorkItem
  selected: boolean
  /** the org slug, for the context menu's "Copy reference" (`@item:org/slug`);
   *  omitted, the entry is absent rather than a token with a guessed org */
  org?: string
  /** the surface's toast, for the menu's copy confirmations */
  toast?: ToastFn
  /** which clock the row's age reads — the list's sort mode, so the number
   *  beside a row agrees with the order it sits in. The agent docket is served
   *  in updated order and has no selector, so it takes the default. */
  ageMode?: DocketSortMode
  /** Re-evaluate relative ages as time advances, even if the poll reuses an item. */
  ageTick: number
  /** w2d5fab0a elements 1 and 2: how deep this row sits, and whether it has
   *  children of its own to fold away. The connecting lines are drawn from
   *  `depth` in CSS rather than with spacer elements. */
  depth?: number
  kids?: number
  folded?: boolean
  onFold?: (slug: string) => void
  /** the subtree fold cannot change anything right now, because a SEARCH is
   *  showing every match regardless of the fold. The arrow is disabled and
   *  says why rather than staying clickable and doing nothing — this file's
   *  standing objection to a live-looking control that is actually inert. */
  foldLocked?: boolean
  onClick: (slug: string) => void
  onDismiss: (item: WorkItem) => void
  facts: Map<string, NodeFacts>
  onFocusAgent?: (agentId: string) => void
  close?: () => void
  /** briefly true after a slug link brought the reader here, so the row the
   *  link meant is identifiable among rows that all look alike */
  flash?: boolean
  rowRef?: (slug: string, el: HTMLDivElement | null) => void
}) {
  const capture = useCallback((el: HTMLDivElement | null) => rowRef?.(item.slug, el), [rowRef, item.slug])
  useSubmittedAsks()
  const attention = flaggedForUser(item)
  const asking = questionWaiting(item)
  // active (white) / attention (orange) / backlog (its own quiet colour) /
  // archived (grey, darker bg). Archived wins over backlog, and attention wins
  // over both — the backend never hands us an archived attention row, but the
  // precedence is written here so the row cannot be ambiguous either way.
  const state = item.archived
    ? 'archived'
    : attention
      ? 'attention'
      : item.status === 'backlogged' ? 'backlog' : 'active'
  const cls = ['mailrow', 'docket-row', state, 'status-' + item.status,
    selected ? 'on' : '', flash ? 'docket-flash' : '',
    depth > 0 ? 'docket-child' : '',
    kids > 0 ? 'docket-parent' : ''].filter(Boolean).join(' ')
  const label = attention ? 'Needs attention' : statusLabel(item.status)
  // DOUBLE-CLICK COPIES THE MENTION (USER 2026-10-27; the bare slug before
  // that, user 2026-09-07 15:41Z). Everything about the gesture and its `Copied!`
  // bubble lives in canvas/rowcopy.tsx, shared with the Presented rows. The menu's
  // "Copy slug" still copies the slug and anchors the bubble at the press that
  // opened it. Without an org there is no token to write, so the slug stays.
  const rowCopy = useRowCopy()
  const mention = org ? refToken({ kind: 'item', org, id: item.slug }) : item.slug
  const copySlugAt = (row: HTMLElement, clientX: number, clientY: number) =>
    rowCopy.copyAt(row, clientX, clientY, item.slug)  // the EXACT slug off the item — never the rendered text
  // USER 2026-10-20: the row and all ticket links use one complete item menu.
  // Only an actual list supplies its local Fold action. Click still toggles
  // selection; the menu's Open details always opens or keeps it open.
  const menu = useContextMenu()
  const agents = useAgentNavRegistry()
  const [staffFeedback, setStaffFeedback] = useState('')
  // Quick staff is offered for a backlogged, unarchived ticket in a real org —
  // the same condition the backend enforces, so a row that cannot be staffed
  // neither shows the entry nor prefetches for it.
  const staffable = ticketStaffable(org, item)
  const announce = (message: string) => { setStaffFeedback(message); toast?.([message]) }
  const staffPath = org ? quickStaffPath(org, item.slug) : ''
  const warmStaffing = () =>
    prefetchQuickStaff<QuickStaffPreview>(staffPath)
  // ⚠ THE WARM-UP STARTS WHEN THE ROW IS DRAWN, NOT WHEN IT IS TOUCHED (user
  // ruling 2026-09-15, measured on beta.5). Hover was already strictly before
  // the right-click, but not by enough: the answer took long enough to build
  // that a normal right-click still arrived while it was in flight, and the
  // menu opened on "Loading current staffing choices…". Drawing the docket is
  // part of the organization loading, so by the time anything is opened the
  // row's answer is in hand. The queue is serialised — see `queueStaffingWarm`.
  useEffect(() => {
    if (staffable) queueStaffingWarm(staffPath)
  }, [staffable, staffPath])
  const pickTimed = () => {
    if (!selected && org) beginOpen('ticket',`${org}/${item.slug}`)
    onClick(item.slug)
  }
  const openDetails = useRef<() => void>(() => {})
  openDetails.current = () => { if (!selected) pickTimed() }
  const rowMenu = (e: React.MouseEvent<HTMLDivElement>, staffing?: QuickStaffPreview): MenuEntry[] => {
    const row = e.currentTarget
    const { clientX, clientY } = e
    const name = item.owner?.node
    const entries = name ? agents?.current?.(name) ?? [] : []
    const fold: MenuEntry | undefined = kids > 0 && onFold && !foldLocked ? {
      label: `${folded ? 'Show' : 'Hide'} ${kids} sub-item${kids === 1 ? '' : 's'}`,
      onSelect: () => onFold!(item.slug),
    } : undefined
    return ticketMenuEntries({ org, item, anchor: row, ownerEntries: entries, toast,
      open: () => openDetails.current(),
      copySlug: () => copySlugAt(row, clientX, clientY),
      fold, staffing, feedback: announce,
      mention: captureTicketMention(row, org, item.slug),
    })
  }
  return (
    // THE NAME IN THE LIST IS THE SLUG (user 2026-09-05). The full descriptive
    // title is printed only in the detail pane; here it is the row's hover
    // title, so nothing is lost and the row stays one line of name.
    <div data-copy-ticket-title={item.title} data-docket-measure={'row:' + item.slug}
      {...objectTooltipProps('ticket', item.slug, org)}
      className={cls} title={item.title} onClick={pickTimed}
      onDoubleClick={(e) => rowCopy.onDoubleClick(e, mention)} ref={capture}
      // ⚠ THE STAFFING LOAD STARTS HERE, NOT ON THE MENU (user requirement
      // 2026-09-15). Hovering or focusing a row precedes the right-click that
      // opens its menu, so by the time the menu exists the request is already
      // in flight or already answered — and `prefetchQuickStaff` hands back the
      // one promise rather than starting a second. The expensive half
      // (providers, catalog, accounts) was loaded once when the org loaded.
      onPointerEnter={() => { if (staffable) void warmStaffing() }}
      onFocus={() => { if (staffable) void warmStaffing() }}
      onContextMenu={(e) => {
        // ⚠ ALREADY IN HAND ⇒ DRAWN WITH THE REST OF THE MENU, in the same
        // synchronous pass, initiating nothing. There is no placeholder to
        // replace and no promise to wait on, which is the difference the user
        // measured: a menu that appears complete versus one that appears
        // loading. An aged answer is still drawn — a refresh is the hover's
        // job, and the staffing door re-checks before it creates anything.
        const held = staffable ? peekQuickStaff<QuickStaffPreview>(staffPath) : undefined
        const opening = menu.open(e, () => rowMenu(e, held))
        if (opening === undefined || !staffable || held) return
        // Nothing held yet (the warm-up has not landed, or it failed): fall
        // back to the awaited path, which is what the placeholder above says.
        void warmStaffing().then(preview => {
          menu.append(ticketStaffEntry(org, item, announce, preview)!, opening)
        }).catch((error: Error) => menu.append(ticketStaffEntry(org, item, announce, undefined, error.message)!, opening))
      }}
      style={depth ? { '--docket-depth': depth } as React.CSSProperties : undefined}>
      {menu.node}
      {staffFeedback && <span className="docket-staff-feedback" role="status">{staffFeedback}</span>}
      {rowCopy.bubble}
      <div className="l1">
        {/* TWO SEPARATE CLICK TARGETS (the approved design's own note): the
            arrow folds, the row selects. A parent's own details stay reachable
            even when it has children, so folding is never the only thing a
            click on a parent can do. */}
        {kids > 0 && (
          <button className={'docket-fold' + (folded ? ' folded' : '')}
            disabled={foldLocked}
            title={foldLocked
              ? `showing all ${kids} sub-item${kids === 1 ? '' : 's'} while a `
                + 'search is active — clear the search to fold again'
              : folded ? `show ${kids} sub-item${kids === 1 ? '' : 's'}`
                : `hide ${kids} sub-item${kids === 1 ? '' : 's'}`}
            aria-expanded={!folded}
            onClick={(e) => { e.stopPropagation(); onFold?.(item.slug) }}>▾</button>
        )}
        <span className="mfrom docket-rowname">{itemName(item)}</span>
        {folded && kids > 0 && (
          <span className="dim docket-subcount" title="Direct sub-items in this view">
            {kids} sub-item{kids === 1 ? '' : 's'}
          </span>
        )}
        {(() => { const age = rowAge(item, ageMode)
          return <ListAge at={age.at} clock={age.clock} /> })()}
      </div>
      <div className="l2">
        <span className={'docket-status status-' + item.status + (attention ? ' attention' : '')}
          title={attention ? undefined : statusHelp(item.status)}>
          {label}
        </span>
        {asking && <span className="docket-qwait" title="An open question on this ticket is waiting in your Inbox">question waiting</span>}
        {/* THE ASSIGNMENT, where the last updater used to be (user ruling
            2026-09-05: assignment is ownership, and it is what the docket
            names). An unowned item says so in words rather than leaving the
            slot blank, because an empty slot reads as "loading". */}
        <span className="docket-updater">
          {/* The compact list keeps the full owner identity, but the identity
              is a label rather than a navigation control. The selected detail
              pane remains the deliberate destination and passes onFocusAgent. */}
          {item.owner
            ? <ActorName actor={item.owner} facts={facts} />
            : <span className="dim">{UNASSIGNED}</span>}
        </span>
        {item.status === 'review' && item.reviewer?.node && (
          <span className="docket-reviewer">
            <span className="dim">Reviewer: </span>
            <ActorName actor={item.reviewer} facts={facts}
              onFocusAgent={onFocusAgent} close={close} />
          </span>
        )}
      </div>
    </div>
  )
})

/** Every ticket-detail section uses the same disclosure contract.  The state
 * is deliberately local to the mounted pane: polling keeps a reader's
 * posture, while DocketPane's slug key resets it when a different ticket is
 * selected, matching the existing docket category-fold convention. */
function DocketSection({ title, summary, children }: {
  title: string
  /** shown beside the title, so a collapsed section still says what it holds */
  summary?: ReactNode
  children: ReactNode
}) {
  const id = useId()
  // Acceptance, verification and the integration review are audit context,
  // not the reader's first answer.  They must start closed on every newly
  // mounted ticket pane, even when another section remains open by default.
  // The state is still local so the reader can expand them for the current
  // visit.  (Integration review: user 2026-09-30.)
  const startsCollapsed = title === 'ACCEPTANCE CONDITIONS' || title === 'VERIFICATION'
    || title === 'INTEGRATION REVIEW'
  const [collapsed, setCollapsed] = useState(startsCollapsed)
  return (
    <section className={(title === 'DESCRIPTION' || title === 'BLOCKED BECAUSE'
      || title.startsWith('BLOCKED BECAUSE') || title === 'WAITING FOR'
      || title.startsWith('ENDED WITHOUT COMPLETING'))
      ? 'docket-desc' : 'docket-detail-section'}
      aria-labelledby={`${id}-heading`}>
      <div className="docket-detail-section-head">
        <h4 id={`${id}-heading`} className={'docket-detail-section-title dim'
          + ((title === 'DESCRIPTION' || title === 'WAITING FOR'
            || title.startsWith('BLOCKED BECAUSE')
            || title.startsWith('ENDED WITHOUT COMPLETING')
            || title === 'ATTACHMENTS')
            ? ' docket-list-heading' : '')}>{title}</h4>
        {summary != null && <span className="docket-detail-section-summary dim">{summary}</span>}
        <button type="button" className="docket-detail-toggle"
          aria-expanded={!collapsed} aria-controls={`${id}-body`}
          aria-label={`${collapsed ? 'Expand' : 'Collapse'} ${title}`}
          title={`${collapsed ? 'expand' : 'collapse'} ${title}`}
          onClick={() => setCollapsed(v => !v)}>
          <span aria-hidden="true">{collapsed ? '\u25b6' : '\u25bc'}</span>
        </button>
      </div>
      <div id={`${id}-body`} hidden={collapsed} className="docket-detail-section-body">
        {children}
      </div>
    </section>
  )
}

export function DocketList({ heading, items, refIndex, onGoToItem, onGoToAgent, mark,
  refWorld, onOpenRef }: {
  heading: string
  items: string[]
  refIndex: MentionIndex
  onGoToItem?: (id: string) => void
  onGoToAgent?: (id: string) => void
  refWorld: RefWorld
  onOpenRef?: (r: ResolvedRef) => void
  /** w2d5fab0a element 4: the two progress lists get DIFFERENT bullets —
   *  a tick for what is finished, an arrow for what is still ahead. They sit
   *  one under the other and read as one wall of dots otherwise, and which
   *  list an entry is in is the single most important thing about it. */
  mark: 'done' | 'next'
}) {
  return (
    <DocketSection title={heading}>
      <div className="docket-list">
      <div className="docket-list-heading dim">{heading}</div>
      {items.length === 0
        ? <div className="dim docket-list-empty">None</div>
        : <ul className={'docket-list-items mark-' + mark}>
            {items.map((t, i) => (
              <li key={i}>
                <DocketSelection field={mark==='done'?'done_so_far':'working_on_next'} text={t} entry={i} format="markdown"><DocketRich inline text={t} refWorld={refWorld} onOpenRef={onOpenRef}
                  mentions={refIndex.size ? { index: refIndex, onPick: onGoToItem } : null} /></DocketSelection>
              </li>
            ))}
          </ul>}
      </div>
    </DocketSection>
  )
}

/** One shared rich-text node for docket prose (spec R1/R4): Markdown, LaTeX and
 *  mention chips through the same pipeline as every other surface. `inline`
 *  is for text drawn inside a line or list entry. */
function DocketRich({ text, inline = false, refWorld, onOpenRef, mentions, className }: {
  text: string; inline?: boolean; refWorld: RefWorld; onOpenRef?: (r: ResolvedRef) => void
  mentions?: MentionWorld | null; className?: string
}) {
  const html = useMemo(() => inline ? inlineMd(text) : md(text), [text, inline])
  return <RefMdBody el={inline ? 'span' : 'div'} className={['md', inline && 'md-inline', className].filter(Boolean).join(' ')}
    html={html} world={refWorld} onOpen={onOpenRef} mentions={mentions} />
}

/** The blocked / waiting / dropped reason. */
export function DocketStateReason({ field, text, refWorld, onOpenRef }: {
  field: string; text: string; refWorld: RefWorld; onOpenRef?: (r: ResolvedRef) => void
}) {
  return <DocketSelection field={field} text={text} format="markdown">
    <DocketRich className="docket-desc-body" text={text} refWorld={refWorld} onOpenRef={onOpenRef} /></DocketSelection>
}

/** Evidence notes (item pane). */
export function DocketEvidenceNotes({ item, refWorld, onOpenRef }: {
  item: WorkItem; refWorld: RefWorld; onOpenRef?: (r: ResolvedRef) => void
}) {
  if (!(item.evidence ?? []).some(ev => ev.note)) return null
  return <DocketSection title="EVIDENCE NOTES"><ul>{(item.evidence ?? []).map((ev, i) => ev.note
    ? <li key={i}><code>{ev.ref}</code>{' · '}<DocketSelection field="evidence.note" text={ev.note} entry={i} format="markdown">
      <DocketRich inline text={ev.note} refWorld={refWorld} onOpenRef={onOpenRef} /></DocketSelection></li> : null)}</ul></DocketSection>
}

/** The manually raised attention reason. */
export function DocketAttentionReason({ reason, refWorld, onOpenRef, refIndex, onGoToItem }: {
  reason: string; refWorld: RefWorld; onOpenRef?: (r: ResolvedRef) => void
  refIndex: MentionIndex; onGoToItem?: (id: string) => void
}) {
  return (
    <DocketRich className="docket-attention-body" text={reason} refWorld={refWorld} onOpenRef={onOpenRef}
      mentions={refIndex.size ? { index: refIndex, onPick: onGoToItem } : null} />
  )
}

/** THE SUMMARY WAS CORRECTED AFTER THE WORK WAS FINISHED (ledger
 *  `work_addendum`).
 *
 *  ⚠ ABOVE THE TWO LISTS, for the same reason the scope notice sits above the
 *  description: the reader this is for is reading the summary, and a sentence
 *  underneath it is a sentence they meet after they have already drawn their
 *  conclusion. The two lists below no longer say what they said when this item
 *  was accepted — that is worth knowing before reading them, not after.
 *
 *  It says nothing about the OUTCOME, because an addendum changes none of it:
 *  the status, the acceptance record, the checks and the evidence on this pane
 *  are still exactly the ones the completion wrote. */
export function DocketPostCompletion({ item, refWorld, onOpenRef }: { item: WorkItem; refWorld: RefWorld; onOpenRef?: (r: ResolvedRef) => void }) {
  const pc = item.post_completion
  if (!pc) return null
  const who = typeof pc.by === 'string' ? pc.by : pc.by?.node
  return (
    <div className="docket-post-completion">
      <div className="docket-post-completion-head">
        Summary amended after completion
        <span className="dim">
          {' · ' + fmtFull(pc.at)}
          {who && ' · by ' + who}
          {pc.count > 1 && ` · ${pc.count} addenda`}
        </span>
      </div>
      <div className="docket-post-completion-detail"><DocketRich text={pc.note} refWorld={refWorld} onOpenRef={onOpenRef} /></div>
      <div className="dim docket-post-completion-foot">
        The lists below were corrected after this item was {pc.status}; its
        acceptance record is unchanged.
      </div>
    </div>
  )
}

/** W09 — acceptance is distinct from a receipt: show the latest explicit
 * classification and retain the complete check sequence for auditability.
 * In particular, a crash and an expected blocked-request control must not
 * collapse into a generic green check. */
export function DocketAcceptance({ item, refWorld, onOpenRef }: { item: WorkItem; refWorld: RefWorld; onOpenRef?: (r: ResolvedRef) => void }) {
  if (!item.acceptance?.length) return null
  return (
    <DocketSection title="ACCEPTANCE CONDITIONS">
      <div className="docket-acceptance">
      <ol className="docket-acceptance-list">
        {item.acceptance.map((a, i) => {
          const c = a.checked
          const cls = c?.classification
          // W10: the newest row is served once, as `checked` — so the number
          // of observations is the backend's count, not the length of the
          // earlier-rows list.
          const checks = a.check_history_count ?? (a.check_history?.length ?? 0)
          return <li key={i} className={'docket-acceptance-item' + (cls === 'met' ? ' is-met' : '')}>
            <div><DocketRich inline text={a.text} refWorld={refWorld} onOpenRef={onOpenRef} /></div>
            {c
              ? <div className="dim docket-acceptance-evidence">
                  <span className="badge">{cls ?? 'legacy check'}</span>
                  {c.result && <span> · result: {c.result}</span>}
                  {c.artifact && <span> · artifact: {c.artifact}</span>}
                  {c.runner && <span> · runner: {c.runner}</span>}
                  {c.execution && <span> · {c.execution}</span>}
                  {c.gate && <span> · gate: {c.gate} ({c.blocked_count ?? 0} blocked)</span>}
                  {c.composition && <span> · composition: {c.composition}</span>}
                  {checks > 1 && <span> · {checks} checks retained</span>}
                </div>
              : <div className="dim docket-list-empty">not checked</div>}
          </li>
        })}
      </ol>
      </div>
    </DocketSection>
  )
}

/** The latest integration verdict and review packet are deliberately shown
 * separately from status/acceptance: approving a candidate does not complete
 * the docket item, and a packet belongs only to the current review cycle. */
export function DocketReviewState({ item, refWorld, onOpenRef }: { item: WorkItem; refWorld: RefWorld; onOpenRef?: (r: ResolvedRef) => void }) {
  const verdict = item.candidate_verdict
  const packet = item.review_packet
  if (!verdict && !packet) return null
  const candidate = verdict?.candidate ?? packet?.candidate
  const evidence = verdict?.evidence ?? packet?.evidence ?? []
  const note = verdict?.note ?? packet?.note
  return (
    // plain like its neighbours and collapsed: nothing here needs the user
    // (user 2026-09-30); the short sha says what the closed section holds
    <DocketSection title="INTEGRATION REVIEW"
      summary={candidate ? <code>{candidate.slice(0, 7)}</code> : undefined}>
      <div className="docket-review-body">
      {verdict && (
        <div className="docket-review-verdict">
          <span className={'docket-status status-' + verdict.decision}>
            {verdict.decision === 'approve' ? 'Candidate approved' : 'Changes requested'}
          </span>
          {' · next: '}
          <span>{typeof verdict.next_actor === 'string'
            ? verdict.next_actor : verdict.next_actor?.node}</span>
        </div>
      )}
      {candidate && <div className="docket-review-candidate"><code>{candidate}</code></div>}
      {note && <DocketRich className="docket-review-note" text={note} refWorld={refWorld} onOpenRef={onOpenRef} />}
      {evidence.length > 0 && (
        <ul className="docket-review-evidence">
          {evidence.map((ev, i) => <li key={i}><code>{ev.ref}</code>{ev.note && <>{' · '}<DocketRich inline text={ev.note} refWorld={refWorld} onOpenRef={onOpenRef} /></>}</li>)}
        </ul>
      )}
      </div>
    </DocketSection>
  )
}


/** W08 — VERIFICATION: what was checked, what it proved, and what review
 *  decided. Three things the pane could not show before, each of which was
 *  previously either invisible or indistinguishable from something else:
 *
 *    · a receipt's RESULT, where an expected negative that fired reads as the
 *      pass it is, a crash reads as no verdict at all, and a check that never
 *      ran is named rather than counted as green;
 *    · the TREE it was measured in, so a result taken on a dirty worktree or
 *      mid-rebase is marked as such instead of reading as evidence for the
 *      clean commit;
 *    · FINDINGS with their dispositions, so "we settled this" is on the item.
 *
 *  Read-only by design. An artifact's provenance belongs to the agent that
 *  recorded it (the recorder is who a `named` grant authorizes against), so
 *  the user downloads and reads here but does not add — unlike ATTACHMENTS
 *  just below, which are the user's own files on the ticket. */
export function DocketVerification({ slug, item, refWorld, onOpenRef }: { slug: string; item: WorkItem; refWorld: RefWorld; onOpenRef?: (r: ResolvedRef) => void }) {
  const receipts = (item.evidence ?? [])
    .map((e, i) => ({ i, e, rc: e.receipt }))
    .filter((r): r is { i: number; e: typeof r.e; rc: WorkReceipt } => !!r.rc)
  const artifacts = item.artifacts ?? []
  const findings = item.findings ?? []
  if (!receipts.length && !artifacts.length && !findings.length) return null
  const open = item.findings_summary?.open ?? []
  return (
    <DocketSection title="VERIFICATION">
      <div className="docket-verification">
      {findings.length > 0 && (
        <>
          <div className="docket-list-heading dim">
            FINDINGS
            <span className="dim">
              {' '}{open.length > 0
                ? `· ${open.length} still open`
                : '· all settled'}</span>
          </div>
          <ul className="docket-finding-list">
            {findings.map((f) => (
              <li key={f.id} className={`docket-finding disp-${f.disposition}`}>
                <span className="docket-finding-id">{f.id}</span>
                <span className={`badge disp-badge disp-${f.disposition}`}>
                  {f.disposition}</span>
                {f.severity && <span className="dim"> {f.severity}</span>}
                <span className="docket-finding-title"> {f.title}</span>
                {f.detail && <div className="docket-finding-detail dim">
                  <DocketRich text={f.detail} refWorld={refWorld} onOpenRef={onOpenRef} /></div>}
                {/* every decision, oldest first — the sequence IS the record */}
                {f.decisions.length > 0 && (
                  <ol className="docket-finding-decisions dim">
                    {f.decisions.map((d, n) => (
                      <li key={n}>{d.disposition}
                        {d.note && <>{' — '}<DocketRich inline text={d.note} refWorld={refWorld} onOpenRef={onOpenRef} /></>}</li>
                    ))}
                  </ol>
                )}
              </li>
            ))}
          </ul>
        </>
      )}
      {receipts.length > 0 && (
        <>
          <div className="docket-list-heading dim">VERIFICATION RECEIPTS</div>
          <ul className="docket-receipt-list">
            {receipts.map(({ i, e, rc }) => {
              const t = rc.tree
              // the tree warning outranks the result: a green number measured
              // on a mixture of two commits is not evidence about either
              const treeWarn = t.in_progress
                ? `${t.in_progress} in progress — this tree was a mixture of two commits`
                : t.state === 'dirty'
                  ? `dirty tree, ${t.dirty_count} uncommitted path(s)`
                  : t.state === 'unresolved'
                    ? (t.detail || 'the tree could not be read')
                    : ''
              return (
                <li key={i} className={`docket-receipt res-${rc.result}`}>
                  <span className={`badge res-badge res-${rc.result}`}>
                    {rc.result.replace('_', ' ')}</span>
                  <span className="dim"> {rc.execution.replace('_', ' ')}</span>
                  <code className="docket-receipt-sha"
                    title={rc.candidate}>{rc.candidate.slice(0, 12)}</code>
                  {e.ref && <span className="docket-receipt-ref"> {e.ref}</span>}
                  {rc.command.length > 0 && (
                    <div className="docket-receipt-cmd dim">
                      <code>{rc.command.join(' ')}</code></div>
                  )}
                  {rc.range_diff && (
                    <div className="dim">
                      range-diff {rc.range_diff.old_tip.slice(0, 8)} →{' '}
                      {rc.range_diff.new_tip.slice(0, 8)}: {rc.range_diff.detail}
                    </div>
                  )}
                  {treeWarn && (
                    <div className="docket-receipt-warn">⚠ {treeWarn}</div>
                  )}
                  {!rc.replay.portable && (
                    <div className="dim">replay: {rc.replay.steps[0]}</div>
                  )}
                  {rc.logs.some((l) => l.unreadable) && (
                    <div className="docket-receipt-warn">
                      ⚠ {rc.logs.filter((l) => l.unreadable).length} log(s) could
                      not be read
                    </div>
                  )}
                </li>
              )
            })}
          </ul>
        </>
      )}
      {artifacts.length > 0 && (
        <>
          <div className="docket-list-heading dim">ARTIFACTS</div>
          <div className="attach-row">
            {artifacts.map((a, n) => a.visible === false
              // withheld, NOT omitted: the row says evidence exists without
              // naming it, exactly as an unreadable dependency does
              ? <span key={`hidden-${n}`} className="attach-chip dim"
                  title="a named artifact you hold no grant on">
                  {a.scope} artifact — not shared with you</span>
              : <a key={a.id} className="attach-chip"
                  href={workItemArtifactUrl(slug, item.slug, a.id)}
                  download={a.name}
                  title={`${a.sha256}\nimmutable — the name is taken and the `
                    + `bytes cannot be replaced`}>
                  <DownloadIcon fontSize="inherit" /> {a.name}
                  <span className="dim"> {fmtBytes(a.bytes)}</span>
                  {a.scope === 'named' && <span className="badge dim">
                    {a.grants_live.length > 0
                      ? `shared with ${a.grants_live.join(', ')}`
                      : 'not shared'}</span>}
                </a>)}
          </div>
        </>
      )}
      </div>
    </DocketSection>
  )
}


/** the ATTACHMENTS section of the pane (user feature 2026-09-10): files and
 *  images ON the ticket itself. Images reuse the chat's own AttachThumb
 *  (bounded thumbnail, lightbox on click, download); everything else is the
 *  established attach-chip download link. Adding uses the same raw-body
 *  upload contract as the chat composer; removal is PERMANENT (record and
 *  bytes both), and the ✕ says so. */
function DocketAttachments({ slug, item, toast, refresh }: {
  slug: string
  item: WorkItem
  toast: ToastFn
  refresh: () => void
}) {
  const [busy, setBusy] = useState(false)
  const fileRef = useRef<HTMLInputElement | null>(null)
  const atts = item.attachments ?? []
  const add = (file: File) => {
    setBusy(true)
    uploadWorkItemAttachment(slug, item.slug, file)
      .then(() => refresh())
      .catch((e: Error) => toast([`attach ${file.name}: ${e.message}`]))
      .finally(() => setBusy(false))
  }
  const remove = (aid: string, name: string) => {
    deleteWorkItemAttachment(slug, item.slug, aid)
      .then(() => { toast([`removed ${name}`]); refresh() })
      .catch((e: Error) => toast([`remove ${name}: ${e.message}`]))
  }
  return (
    // NOT `.docket-list`: that class means "one of the two progress lists"
    // to tests and styles alike (§6 counts exactly two); this section keeps
    // the same margins via its own rule
    <DocketSection title="ATTACHMENTS">
      <div className="docket-attachments">
      {atts.length > 0 && (
        <div className="attach-row">
          {atts.map((a) => {
            const href = workItemAttachmentUrl(slug, item.slug, a.id)
            return isImg(a.name)
              ? <AttachThumb key={a.id} href={href} name={a.name}
                  meta={fmtBytes(a.bytes)}
                  removeTitle="remove from this item — permanent"
                  onRemove={() => remove(a.id, a.name)} />
              : <a key={a.id} className="attach-chip" href={href}
                  download={a.name} title="download">
                  <DownloadIcon fontSize="inherit" /> {a.name}
                  <span className="dim"> {fmtBytes(a.bytes)}</span>
                  <button className="chip-x" title="remove from this item — permanent"
                    onClick={(e) => { e.preventDefault(); e.stopPropagation()
                      remove(a.id, a.name) }}>
                    <CloseIcon fontSize="inherit" /></button>
                </a>
          })}
        </div>
      )}
      {/* the same paperclip every other attach control wears (user
          2026-09-17). This was the one attachment control in the app with no
          glyph at all; the label, size, placement and tooltip are unchanged. */}
      <button type="button" className="badge docket-attach-add" disabled={busy}
        title="attach images or files to this item"
        onClick={() => fileRef.current?.click()}>
        <AttachIcon fontSize="inherit" /> {busy ? 'attaching…' : 'Attach files…'}</button>
      <input type="file" ref={fileRef} style={{ display: 'none' }} multiple
        aria-label="attach files to this item"
        onChange={(e) => {
          [...(e.target.files ?? [])].forEach(add)
          e.target.value = ''
        }} />
      </div>
    </DocketSection>
  )
}

/** Exported for the Attention view, which shows a flagged ticket with this
 *  exact pane (user 2026-09-29) rather than a copy that could drift. */
export function DocketPane(props: ComponentProps<typeof FullDocketPane>) {
  const { slug, item } = props
  const [loaded, setLoaded] = useState<{ slug: string; id: string; item: WorkItem } | null>(null)
  const [error, setError] = useState('')
  const [retry, setRetry] = useState(0)
  useEffect(() => {
    if (item.view !== 'list') return
    let current = true
    setError('')
    getWorkItem(slug, item.slug).then(({ item: full }) => {
      if (current) setLoaded({ slug, id: item.slug, item: full })
    }).catch((e: Error) => { if (current) setError(e.message) })
    return () => { current = false }
  }, [slug, item.slug, item.rev, item.view, item.view_revision, retry])
  const full = item.view !== 'list' ? item
    : loaded?.slug === slug && loaded.id === item.slug ? loaded.item : null
  useOpenCommit('ticket',`${slug}/${item.slug}`,!!full)
  // Keep the inner pane mounted through refreshes: its reply draft belongs to
  // the selected item, not the newest HTTP request. Never reuse it across orgs.
  return <>
    {error && <div role="alert">Could not refresh this item: {error}{' '}
      <button onClick={() => setRetry(n => n + 1)}>Retry</button></div>}
    {full ? <FullDocketPane key={`${slug}/${item.slug}`} {...props} item={full} />
      : <div className="dim pad" role="status">Loading item details…</div>}
  </>
}

function FullDocketPane({ slug, item, toast, asksById, onDismiss, close, onFocusAgent,
  facts, refIndex: panelIndex, onGoToItem, refWorld, onOpenRef, refresh, hostPlaces }: {
  /** The pane's host scrolls it itself when it opens (the Attention queue: one scroll to the bottom owed to the
   *  selected ticket, which any input of the reader cancels). This pane then writes nothing on mount: ONE placement
   *  with ONE cancel (the follow-bottom design, user 2026-12-08 mf364dac5fa5f). Its own scroll below knew nothing
   *  of that cancel, ran when the full ticket arrived, and put a reader who had already moved back at the bottom. */
  hostPlaces?: boolean
  slug: string
  item: WorkItem
  toast: ToastFn
  asksById: Map<string, AskInfo>
  onDismiss: (item: WorkItem) => void
  close: () => void
  onFocusAgent?: (agentId: string) => void
  facts: Map<string, NodeFacts>
  refIndex: MentionIndex
  onGoToItem?: (id: string) => void
  refWorld: RefWorld
  onOpenRef?: (r: ResolvedRef) => void
  /** immediate list refetch after an attachment mutation — the 5 s poll
   *  alone would leave the pane showing the pre-mutation copy */
  refresh: () => void
}) {
  const refIndex = useProseAgentIndex(slug, item, panelIndex)
  // what this window has shown of the ticket, for attract mode to diff against the next time it opens it
  // changed (attract/ticketsnap.ts; in memory only)
  useEffect(() => { recordTicketSnapshot(slug, item) }, [slug, item.slug, item.rev])  // eslint-disable-line react-hooks/exhaustive-deps
  const attention = flaggedForUser(item)
  const didInitialAttentionScroll = useRef(false)
  const paneHead = useRef<HTMLDivElement>(null)
  useLayoutEffect(() => {
    if (didInitialAttentionScroll.current) return
    didInitialAttentionScroll.current = true
    if (!attention || hostPlaces) return
    const detail = paneHead.current?.closest<HTMLElement>('.mailer-read')
    if (detail) detail.scrollTop = detail.scrollHeight
  }, [attention])
  const label = attention ? 'Needs attention' : statusLabel(item.status)
  const canDismiss = item.attention_sources.includes('manual')
  const assignee = item.owner
  // The server includes archived predecessors which are absent from tree roots.
  // An older server can still display participants, but cannot route to them.
  const recipients = item.reply_recipients ?? [
    ...(assignee ? [{ node: assignee.node, role: 'owner' as const,
      state: item.owner_state === 'missing' ? 'missing' as const
        : item.owner_state === 'retired' ? 'retired' as const : 'live' as const }] : []),
    ...item.participants.filter((node) => node !== assignee?.node).map((node) => ({
      node, role: 'participant' as const, state: 'missing' as const,
    })),
  ]
  const participants = recipients.filter((r) => r.role === 'participant')
  // This pane is keyed by ticket slug. Polling must never redirect a draft.
  const flagRaiser = item.manual_attention?.by && typeof item.manual_attention.by === 'object'
    ? item.manual_attention.by.node : undefined
  const [replyTo, setReplyTo] = useState(flagRaiser ?? assignee?.node ?? '')
  const [replyBusy, setReplyBusy] = useState(false)
  const currentOwner = useRef(assignee?.node ?? '')
  currentOwner.current = assignee?.node ?? ''
  const recipient = recipients.find((r) => r.node === replyTo)
  const unavailable = !recipient || recipient.state === 'missing'
  const showRecipientPicker = participants.length > 0 || !replyTo
    || (!!replyTo && replyTo !== assignee?.node)
  const manualAttn = item.manual_attention
  // the state's own information, chosen BY THE CURRENT STATUS rather than by
  // whichever field happens to be populated: a stale value must never be
  // rendered as if it described where the item stands now
  const stateInfo =
    item.status === 'blocked'
      // a row recorded as `waiting` before the state was removed (user
      // 2026-09-07) arrives as blocked with legacy_status set and its
      // reason already carried into blocked_reason by the backend
      ? { heading: item.legacy_status === 'waiting'
            ? 'BLOCKED BECAUSE (recorded as waiting before 2026-09-07)'
            : 'BLOCKED BECAUSE',
          text: item.blocked_reason ?? '' }
      : item.status === 'waiting'
        // an OLDER backend that still serves the word: show what it sent
        ? { heading: 'WAITING FOR', text: item.waiting_reason ?? '' }
        : item.status === 'dropped'
          // the heading says the outcome, not just the field name: `Dropped`
          // is the status word, and what the reader needs beside it is that
          // this work ENDED and was not completed
          ? { heading: 'ENDED WITHOUT COMPLETING — WHY',
              text: item.dropped_reason ?? '' }
          : null
  // as an actor line does: close first, or the desk opens behind this modal
  const goToAgent = onFocusAgent
    ? (id: string) => { close(); onFocusAgent(id) }
    : undefined
  return (
    <DocketSelectionContext.Provider value={{org:slug,slug:item.slug}}>
      {/* THE ONLY PLACE THE FULL DESCRIPTIVE TITLE IS PRINTED (user
          2026-09-05) — the list is named by slug alone. */}
      <MentionLanding org={slug} kind="work" id={item.slug} refs={{ world: refWorld, onOpen: onOpenRef }} />
      <div ref={paneHead} className="mailer-head docket-pane-head" data-copy-ticket-title={item.title}>
        <DocketSelection field="title" text={item.title}><b>{item.title || '(untitled)'}</b></DocketSelection>
        <span className="spacer" />
        
      </div>
      <div className={'dim docket-pane-sub' + (attention ? ' docket-pane-sub-attn' : '')}>
        <span className={'docket-status status-' + item.status + (attention ? ' attention' : '')}
          title={attention ? undefined : statusHelp(item.status)}>
          {label}
        </span>
        <SlugText item={item} />
        {/* the open ticket says when in full; its row says how long ago (USER
            2026-10-29 m019c9500d23a "A7 ... full date and time in header of
            detail tab") */}
        {' · Updated ' + fmtFull(item.docket_at ?? item.at)}
        {/* ASSIGNED TO, not "updated by": the docket names who HOLDS the item.
            Who wrote the latest status is history and stays in the history
            rows, where it is one entry among the others rather than the line
            the eye lands on. */}
        {assignee?.node && (
          <>
            {' · Assigned to '}
            <ActorName actor={assignee} facts={facts}
              onFocusAgent={onFocusAgent} close={close} />
          </>
        )}
        {item.status === 'review' && item.reviewer?.node && (
          <>
            {' · Reviewer '}
            <ActorName actor={item.reviewer} facts={facts}
              onFocusAgent={onFocusAgent} close={close} />
          </>
        )}
      </div>
      {participants.length > 0 && (
        <div className="docket-participants">
          <span className="dim">Participants</span>
          {participants.map((r) => (
            <span className="docket-participant" key={r.node}>
              <ActorName actor={{ node: r.node, generation: 0 }} facts={facts}
                availability={r.state} onFocusAgent={onFocusAgent} close={close} />
              {r.state !== 'live' && <span className="dim">
                {r.state === 'retired' ? '(retired)' : '(unavailable)'}
              </span>}
            </span>
          ))}
        </div>
      )}
      {/* THE DESCRIPTION, first thing in the pane (user 2026-09-05): the
          problem currently faced, then the proposed solution, then every
          remaining requirement (user 2026-09-12). Mandatory on every item
          created from now on; older items may genuinely have none, and that
          is said plainly rather than papered over.

          It is the one prose field on this pane that is FULL MARKDOWN and
          may be arbitrarily long, so it gets its own component: the rest of
          the pane's prose is short, single-paragraph and stays `RefProse`. */}
      <DocketSection title="DESCRIPTION">
        {/* ⚠ ABOVE THE DESCRIPTION, NOT BESIDE THE PANE (W09). An item whose
            description has stopped being the complete scope used to say so
            nowhere: it rendered like any other. The reader this protects is
            the one who opens the item, reads the first thing in the pane and
            starts building — so the sentence has to be the thing they read
            first, before the text it is a warning about. `incomplete` means
            content was lost and is a warning; `rolled_over` means nothing was
            lost and is a pointer. Absent on an older backend, and null
            whenever the description IS the whole scope. */}
        {item.objective_notice && (
          <div className={'docket-desc-notice ' + item.objective_notice.kind}
               role={item.objective_notice.kind === 'incomplete'
                       ? 'alert' : undefined}>
            <div className="docket-desc-notice-head">
              {item.objective_notice.kind === 'incomplete' ? '⚠ ' : ''}
              {item.objective_notice.headline}
            </div>
            <div className="docket-desc-notice-detail">
              {item.objective_notice.detail}
            </div>
          </div>
        )}
        {item.objective
          ? <DocketSelection field="objective" text={item.objective} format="markdown"><DocketDescription text={item.objective} slug={slug}
              world={refWorld} onOpen={onOpenRef}
              index={refIndex} onPick={onGoToItem} /></DocketSelection>
          : <div className="dim docket-list-empty">
              no description — this item predates the rule that every item
              states its problem and proposed solution
            </div>}
      </DocketSection>
      {/* STATE INFORMATION (user 2026-09-05). Blocked and dropped each owe an
          explanation, so the pane shows the one that belongs to the state the
          item is actually in. Older blocked items may carry none: say that
          rather than render an empty box. Reasons for states the item has
          left are not shown — the backend clears them. */}
      {stateInfo && (
        <DocketSection title={stateInfo.heading}>
          {stateInfo.text
            ? <DocketStateReason field={item.status==='blocked'?'blocked_reason':'dropped_reason'} text={stateInfo.text}
                refWorld={refWorld} onOpenRef={onOpenRef} />
            : <div className="dim docket-list-empty">
                not recorded — this item entered {item.status} before the rule
                that the state says why
              </div>}
        </DocketSection>
      )}
      <DocketReviewState item={item} refWorld={refWorld} onOpenRef={onOpenRef} />
      <DocketPostCompletion item={item} refWorld={refWorld} onOpenRef={onOpenRef} />
      <DocketList heading="DONE SO FAR" items={item.done_so_far} mark="done"
        refIndex={refIndex} onGoToItem={onGoToItem} onGoToAgent={goToAgent}
        refWorld={refWorld} onOpenRef={onOpenRef} />
      <DocketList heading="WORKING ON / NEXT" items={item.working_on_next}
        mark="next" refIndex={refIndex} onGoToItem={onGoToItem}
        onGoToAgent={goToAgent}
        refWorld={refWorld} onOpenRef={onOpenRef} />
      <DocketEvidenceNotes item={item} refWorld={refWorld} onOpenRef={onOpenRef} />
      <DocketAcceptance item={item} refWorld={refWorld} onOpenRef={onOpenRef} />
      <DocketVerification slug={slug} item={item} refWorld={refWorld} onOpenRef={onOpenRef} />
      <DocketAttachments slug={slug} item={item} toast={toast}
        refresh={refresh} />
      {manualAttn && (
        <DocketSection title="MANUAL ATTENTION">
          <div className="docket-attention-box">
            <div className="docket-question-head docket-attention-head">
              <span>Manual attention from{' '}
                <ActorName actor={manualAttn.by} facts={facts}
                  onFocusAgent={onFocusAgent} close={close} />
              </span>
              {canDismiss && (
                <button type="button" className="badge docket-dismiss"
                  title="clear this manually-raised flag"
                  onClick={() => onDismiss(item)}>
                  Dismiss with no comment
                </button>
              )}
            </div>
          {/* the reason is written as several lines; a plain <div> ran them together */}
          <DocketAttentionReason reason={manualAttn.reason} refWorld={refWorld}
            onOpenRef={onOpenRef} refIndex={refIndex} onGoToItem={onGoToItem} />
          </div>
        </DocketSection>
      )}
      {item.questions.map((q) => {
        const ask = asksById.get(q.ask_id)
        // a batch card may cover tabs from OTHER items too (one agent, one
        // open batch) — the full card still answers ALL its tabs together
        // (Astra ruling: preserve original full-batch answer semantics,
        // never silently submit only the tabs shown here), so a note makes
        // that linkage explicit instead of implying this box is scoped to
        // just this item's tab.
        const otherTabs = ask?.tabs && ask.tabs.length > (q.tabs?.length ?? 0)
        return (
          <DocketSection key={q.ask_id} title={`QUESTION FROM ${q.node}`}>
            <div className="docket-question-box">
              <div className="docket-question-head">
              Question from{' '}
              <AgentName id={q.node} tier={facts.get(q.node)?.tier}
                onFocus={(id) => { close(); onFocusAgent?.(id) }} />
              </div>
            {otherTabs && (
              <div className="dim docket-question-note">
                this batch also covers other items — answering it resolves every tab at once
              </div>
            )}
            {ask
              ? <AskCard ask={ask} slug={slug} toast={toast}
                  refs={{ world: refWorld, onOpen: onOpenRef }} />
              : <div className="dim">this question is no longer open</div>}
            </div>
          </DocketSection>
        )
      })}
      {assignee || recipients.length > 0 || replyTo ? (
        <DocketSection title="REPLY">
          <div className="dim docket-reply-label">
            {showRecipientPicker ? (
              <div className="docket-reply-picker">
                Reply to
                {/* THE searchable picker wherever an agent is chosen (USER 2026-12-04; pickfield.tsx; @coordinator-opus
                    2026-12-04: this selector is one of those places). Each recipient is drawn as every agent name
                    is, with its hover card and its menu; one that is gone is listed and cannot be picked. Typing
                    narrows the list, which replaces the old type-ahead. Escape closes the list first. */}
                <PickField className="docket-reply-select" label="Reply to" placeholder="Choose a recipient" value={replyTo} disabled={replyBusy}
                  describe={recipient
                    ? `${recipient.role === 'owner' ? 'Assignee' : recipient.role === 'attention_raiser' ? 'Attention flag raiser' : 'Participant'}${recipient.state === 'retired'
                      ? ' — retired; waits for rehire' : recipient.state === 'missing' ? ' — unavailable' : ''}`
                    : replyTo ? 'Unavailable recipient' : 'Choose a recipient'}
                  options={[
                    ...(replyTo && !recipient ? [{ id: replyTo, kind: 'agent' as const, tier: facts.get(replyTo)?.tier, disabled: true, ariaLabel: `${replyTo} — unavailable` }] : []),
                    ...recipients.map((r) => ({
                      id: r.node, kind: 'agent' as const, tier: r.state === 'missing' ? undefined : facts.get(r.node)?.tier, disabled: r.state === 'missing',
                      title: `${r.role === 'owner' ? 'Assignee' : r.role === 'attention_raiser' ? 'Attention flag raiser' : 'Participant'}${r.state === 'retired'
                        ? ' — retired; waits for rehire' : r.state === 'missing' ? ' — unavailable' : ''}`,
                      ariaLabel: `${r.node}, ${r.role === 'owner' ? 'assignee' : r.role === 'attention_raiser' ? 'attention flag raiser' : 'participant'}${r.state === 'retired'
                        ? ', retired; waits for rehire' : r.state === 'missing' ? ', unavailable' : ''}`,
                    })),
                  ]}
                  optionProps={(o) => agentNavProps(o.id)}
                  renderOption={(o) => <span className="docket-reply-identity"><AgentName id={o.id} tier={o.tier ?? undefined} /></span>}
                  onPick={(o) => { if (o.id) setReplyTo(o.id) }} />
              </div>
            ) : <>
              Reply to{' '}
              <ActorName actor={assignee} facts={facts}
                onFocusAgent={onFocusAgent} close={close} />
              {' · assigned to this item'}
            </>}
          </div>
          {unavailable && <div className="dim docket-reply-note" role="status">
            {replyTo ? `${replyTo} is unavailable. Choose a recipient to send this draft.`
              : 'Choose a recipient to send this draft.'}
          </div>}
          {recipient?.state === 'retired' && <div className="dim docket-reply-note">
            {recipient.node} is retired — the reply waits for rehire.
          </div>}
          <MailReplyBox target={replyTo || undefined} slug={slug} toast={toast} sendDisabled={unavailable} selectionActions
            onSend={(text, attachments, notice, _broadcast, objectTarget, selections) => {
              if (unavailable) return Promise.reject(new Error('Recipient unavailable'))
              setReplyBusy(true)
              return (objectTarget ? sendLinkedReply(slug, replyTo, text, selections?.length ? [objectTarget,...selections] : objectTarget, attachments, notice).then(r => ({ ...r, to: replyTo }))
                : replyWorkItem(slug, item.slug, text, replyTo, attachments, notice, selections))
                .then((r) => {
                  const sentTo = r.to ?? replyTo
                  toast([r.deferred
                    ? `${sentTo} is archived — the reply waits for rehire`
                    // SAY WHICH IT WAS. A notice can silently fall back to
                    // ordinary mail, so the toast reports what the SERVER
                    // did (r.notice), never what the toggle asked for.
                    : r.notice ? `sent to ${sentTo} as a notice`
                      : `sent to ${sentTo}`, ...(r.warnings ?? [])])
                  // a reply to this ticket went to that agent: its chat opens on it
                  // (mailboxpref.ts); one that waits for a rehire reached nobody yet
                  if (!r.deferred && sentTo) replySentOnObject(slug, sentTo)
                  setReplyTo(currentOwner.current)
                })
                .catch((e: Error) => {
                  toast([`error: ${e.message}`])
                  throw e
                })
                .finally(() => setReplyBusy(false))
            }} />
        </DocketSection>
      ) : (
        <DocketSection title="REPLY">
        <div className="dim docket-reply-label">
          nobody is assigned to this item — there is nobody to reply to
        </div>
        </DocketSection>
      )}
    </DocketSelectionContext.Provider>
  )
}
