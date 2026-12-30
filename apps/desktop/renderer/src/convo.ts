import { STEP_MS, drawnBySoftware } from './slowmotion'
import type { ReplyContext } from './eventReply'
import type { DraftAttachment } from './draftstore'
// convo.ts — ONE conversation model per node, owned outside React.
//
// Why this exists (user bug 2026-08-02: "the switchboard desk going out of sync
// with the individual agent desks"). A node's chat is rendered by up to two
// DeskChat instances — its own card and its switchboard panel — and each one
// used to keep a PRIVATE copy: its own fetch, its own live rows, its own
// draft/thinking buffers, its own busy-gated poller. Two independent models of
// one conversation diverge by construction; per-node event routing (22cc281)
// fixed which desk got an event, not the fact that each desk was accumulating
// its own answer. Whichever view happened to miss an event stayed wrong until
// it remounted.
//
// So the model moves here and the views become renderers of it. Both instances
// read the same object, so they cannot disagree — not "usually agree", cannot.
// This is the user's "store less, derive more" direction applied at the level
// where it pays: one store, one poller, one reconciliation, N views.
//
// It also costs LESS than what it replaces: one fetch per node instead of one
// per mounted view.

import { getChat, isRequestCancelled } from './api'
import { decodeEventRow, record } from './events/decode'
import { segmentAllMailIds, segmentClientOps, segmentMailIds } from './events/wire'
import type { ChatMessage, ChatPayload } from './types'
import { applyAssistantDelta, assistantIds, isAssistantDelta, isAssistantSnapshot, mergeAssistantRows, uniqueFileCards } from './assistantMessages'
import type { LiveRow, PulseEvent, StreamEvent } from './canvas/shared'
import { useCallback, useContext, useEffect, useSyncExternalStore } from 'react'
import { OrgRecordContext } from './recordsession'
import { watchNode } from './streamrooms'
import { readToolTokens } from './tokenmetrics'
import { noteStallTrigger } from './stallactions'
import { acceptShellOutput } from './shelloutput'
import type { ShellOutputFrame } from './shelloutput'
import type { ToolTokenCount } from './types'

/** Only the newest CHAT_WINDOW rows are fetched and rendered; scrolling to the
 *  top pages another window in. The cost that bites is DOM size — every row
 *  carries markdown and tool chips — so this is deliberately small. */
export const CHAT_WINDOW = 8
export const MAX_WINDOW = 1_000_000   // expanded only on viewport demand or history scrolling
const MAX_PAGING_BATCH = 64

// A successful HTTP response need not be a successful page. Repeated rows
// used to retrigger the desk's viewport fill on every store notification.
function olderPageProgress(current: ChatPayload, page: ChatPayload): boolean {
  const oldest = current.messages[0]?.seq
  const ids = new Set(current.messages.map(row => row.row_id ?? row.event_id ?? row.seq))
  return page.messages.some(row => !ids.has(row.row_id ?? row.event_id ?? row.seq)
    && (typeof oldest !== 'number' || typeof row.seq !== 'number' || row.seq < oldest))
}

/** Pagination describes the retained rows. Dropping known history reopens it,
 * even after a previous visit reached the true start. Rust cursors are seqs;
 * an opaque legacy cursor cannot be moved, so refresh that tail in full. */
function retainTail(chat: ChatPayload, count: number): ChatPayload {
  if (chat.messages.length <= count) return chat
  const messages = chat.messages.slice(-count)
  const oldest = messages[0]?.seq
  const before = /^a\d+$/.test(chat.conversation_id ?? '') && typeof oldest === 'number'
    ? String(oldest) : undefined
  return { ...chat, messages, has_older: true, before,
    ...(before === undefined ? { after: undefined } : {}) }
}

/** Rows a STREAM-fed desk may hold beyond its window before the oldest are
 *  dropped (deskbounded.test.tsx: a pinned desk at the bottom of a busy stream
 *  kept every committed row for ever, user report 2026-11-06). Slack keeps the
 *  trim to once per STREAM_SLACK rows instead of once per row. */
export const STREAM_SLACK = 32

/** The most rows a desk keeps while its reader is up in history (`paged`): ten
 *  live windows. Past it rows leave from the LIVE end, never from under the
 *  reader; they come back through the ordinary tail fetch when the desk returns
 *  to the bottom ("jump to bottom", or scrolling down: collapseWindow). */
export const PAGED_CAP = 10 * (CHAT_WINDOW + STREAM_SLACK)

/** Some desk showing this transcript has a reader who is not following the live end (setFollowing). */
const reading = (e: Entry): boolean => !!e.readers?.size

/** Bound what a desk retains.
 *  - At the bottom (not paged): the window plus STREAM_SLACK, oldest rows out;
 *    older history stays reachable through the cursor retainTail leaves.
 *  - Up in history (paged): at most PAGED_CAP rows, newest rows out. `after` is
 *    cleared so the next fetch is the whole tail rather than a delta from a
 *    newest row that is no longer held, and stream commits for rows beyond the
 *    cut are forgotten (they are re-fetched on the way down).
 *  The OLDEST rows are cut only while every desk on this agent follows the live end: one reader, on any of them,
 *  keeps what is above them (USER 2026-12-08 mf364dac5fa5f, the feed-scroll design; `Entry.readers`). */
function boundTranscript(e: Entry, chat: ChatPayload, paged = e.s.paged): ChatPayload {
  if (paged || reading(e)) {
    if (chat.messages.length <= PAGED_CAP && reading(e)) return chat
    // A paged desk is not always a reader up in history: the desk's own
    // viewport fill pages while the reader still follows the live end. That
    // reader must keep the NEWEST rows (cut the oldest), or the tail goes stale
    // with no jump-to-bottom shown (Session 0 capture, int-credit-sol-2).
    if (!reading(e)) {
      // ⚠ A FOLLOWING READER KEEPS WHAT THE FILL NEEDED, NOT PAGED_CAP (4.8.1 item 7). A desk the viewport
      // fill paged once, whose reader still follows the live end, kept every new row up to PAGED_CAP (400):
      // a pinned desk on a busy agent grew by every event for hours (soak 2026-12-02: +8 event rows per
      // cycle on each pinned desk, the DOM growth of the user's long sessions). It now keeps the rows the
      // fill held plus STREAM_SLACK, newest rows in, so what filled the viewport always stays (no re-fill
      // loop). A reader up in history (any desk's, `readers`) still holds up to PAGED_CAP, as before.
      // (never while a page is in flight, as at the bottom below: cutting the tail then would open a gap
      // between it and the older page that lands on top of it)
      const keep = e.s.loadingOlder || e.pageInFlight ? PAGED_CAP
        : Math.min(PAGED_CAP, Math.max(e.filled ?? 0, e.s.win, CHAT_WINDOW) + STREAM_SLACK)
      if (chat.messages.length <= keep) return chat
      const kept = retainTail(chat, keep)
      const oldest = kept.messages[0]?.seq
      if (typeof oldest === 'number') {
        for (const [id, row] of e.committedRows) if (typeof row.seq === 'number' && row.seq < oldest) e.committedRows.delete(id)
      }
      return kept
    }
    const messages = chat.messages.slice(0, PAGED_CAP)
    const newest = messages.at(-1)?.seq
    if (typeof newest === 'number') {
      for (const [id, row] of e.committedRows) if (typeof row.seq === 'number' && row.seq > newest) e.committedRows.delete(id)
    }
    return { ...chat, messages, after: undefined }
  }
  if (e.s.loadingOlder || e.pageInFlight) return chat
  const keep = Math.max(CHAT_WINDOW, e.s.win)
  if (chat.messages.length <= keep + STREAM_SLACK) return chat
  const bounded = retainTail(chat, keep)
  const oldest = bounded.messages[0]?.seq
  if (typeof oldest === 'number') {
    for (const [id, row] of e.committedRows) if (typeof row.seq === 'number' && row.seq < oldest) e.committedRows.delete(id)
  }
  return bounded
}

function stalledPage(slug: string, nid: string, reason: string): void {
  console.warn('Transcript pagination stopped', { slug, nid, reason })
}
const BUSY_POLL_MS = 2500      // heartbeat while the payload says busy
const IDLE_POLL_MS = 7000      // heartbeat otherwise — slower, never off
const HISTORY_RETRY_MS = 5000
const NUDGE_MS = 200           // burst coalescing for the post-event refetch
/** How long an unsettled fetch may hold the refresh gate before a later tick
 *  is allowed past it. Comfortably above the request ceiling api.ts imposes,
 *  so in ordinary operation this never fires — it exists for the case where
 *  that ceiling is itself unavailable (no AbortSignal.timeout) or is somehow
 *  not honoured, because a frozen desk must not be reachable by ANY route. */
export const STALL_MS = 60_000

/** An optimistic ghost, plus HOW MANY copies of its text the server already
 *  showed when it was created.
 *
 *  Graduation used to be "does any of the last 20 user messages contain this
 *  text" — with no regard for WHEN. Send "continue" twice and the second ghost
 *  matched the FIRST message and vanished in 30 ms, so the preview never
 *  appeared (user report 2026-08-03, measured: 2.92 s of ghost on the first
 *  send, 0.03 s on the second). Short repeated messages are the common case,
 *  not an edge one.
 *
 *  Counting rather than timestamping is deliberate: it needs no clock
 *  comparison between browser and server, so no skew can retire a ghost early.
 *  A stale baseline can only over-count what was already there, which keeps a
 *  ghost a moment longer — erring toward showing the message, which is the
 *  direction this whole class of bug wants. */
export interface PendingGhost {
  replies?: ReplyContext[]
  reply?: ReplyContext | null
  attachments?: DraftAttachment[]
  error?: string
  /** client-minted identity — the render key. Ghosts retire from the MIDDLE
   *  of the list (dropOne), where an index key renames every ghost below the
   *  one that left. */
  id: number
  /** Returned by the server for a typed send; never inferred from its body. */
  mailId?: string
  /** THE SUBMISSION'S OWN NAME, minted by the composer BEFORE the POST left
   *  (sent as `client_op`; the server stores it on the mail entry and every
   *  projection carries it — PendingMail.client_op, mail segment rows).
   *
   *  This is what closes the window `mailId` cannot: the mail id only exists
   *  once the response returns, and until then the durable copy — announced
   *  by a payload the busy-node event stream refetched mid-flight — was
   *  UNRECOGNIZABLE to this ghost, so the message rendered twice (ghost +
   *  typed pending bubble) for the whole round trip, on every send to a busy
   *  agent. With `op` the very first payload showing any representation of
   *  this submission retires the ghost by identity — never by body, so two
   *  identical texts from two submissions stay two messages.
   *
   *  It also outranks `failed`: a POST whose connection died after the server
   *  stored the mail (a backend restart mid-send) used to leave a permanent
   *  "failed" ghost beside the delivered message; op-evidence in a later
   *  payload proves the send DID land, and the honest correction is to
   *  retire the false failure. */
  op?: string
  text: string
  seen: number
  /** Same-text sends already queued when this send was made. */
  queuedSeen: number
  /** the newest transcript `seq` the payload showed when this ghost was made.
   *  It is what makes the ghost's retirement REACHABLE: see `legacyGhostVisible`.
   *  UNKNOWN_SEQ when no payload had loaded yet — see addPending. */
  seq0: number
  /** when this ghost was made (Date.now). The floor under the idle rule —
   *  see CMD_GRACE. */
  at: number
  /** the server answered `command: true` for this send, and it was neither
   *  `immediate` nor `compacting` (desk.tsx marks it — see markGhostCommand).
   *  A command files NO durable copy, so `pending_mail` never covers it and
   *  its only graduation is the transcript row it becomes. That makes it the
   *  one ghost that can outlive its own turn. */
  cmd?: boolean
  /** the turn ended and nothing was ever written: this ghost is not waiting,
   *  it FAILED. Rendered as a visible failure the user can dismiss, never
   *  silently dropped — a message that disappears is worse than one that
   *  hangs, because the user cannot tell whether it went. */
  failed?: boolean
  /** Notice-send: whether this message was sent as a passive notice */
  notice?: boolean
}

/** How long a command ghost is given before an idle server counts as proof
 *  that nothing is coming (user bug 2026-09-03).
 *
 *  ⚠ This is a FLOOR, not the rule. The rule is evidence — `busy: false` from
 *  a fetch issued after the send — and this exists only to survive the gap
 *  where the optimistic `markBusy` has been corrected by a payload the turn
 *  has not started filling yet: the CLI can take seconds to boot, and during
 *  that window the server truthfully says "no turn is running" about a
 *  command that is about to run perfectly well. Killing a ghost there would
 *  turn a working command into a phantom failure, which is the same defect
 *  wearing the other face. */
export const CMD_GRACE = 20000

/** A ghost made before the first payload loaded has no seq baseline. It used
 *  to get `-1` ("my message will be row 0") — but the composer is enabled
 *  before the first load, and on a node whose transcript is already long the
 *  first payload's window starts far past row 0, so `scrolledPast` retired the
 *  ghost on a payload that might not yet carry the mail (POST racing GET): the
 *  message was on screen NOWHERE for a poll interval. Unknown must mean
 *  "cannot scroll past me yet"; the first payload re-baselines it
 *  (see refreshConvo). */
const UNKNOWN_SEQ = Number.MAX_SAFE_INTEGER

/** ghost identity mint — see PendingGhost.id */
let GHOST_ID = 0

/** a fresh submission name (PendingGhost.op / the POST's `client_op`) —
 *  minted BEFORE the send leaves, which is the whole point: it is the one
 *  identity both the ghost and the server's durable copy can carry without
 *  waiting for the response. Crypto-strong where available; the fallback
 *  only needs to be unique within one tab's sends. */
export function mintClientOp(): string {
  const c = (globalThis as { crypto?: { randomUUID?: () => string } }).crypto
  return c?.randomUUID?.()
    ?? `op-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 10)}`
}

/** Legacy responses lack a stable mail id. Require an actual replacement
 *  after this send's baseline, including a complete pending queue. */
function legacyGhostVisible(c: ChatPayload, g: PendingGhost): boolean {
  if (!c.windowed) return serverCopies(c, g.text) > g.seen
  if (g.seq0 === UNKNOWN_SEQ) return serverCopies(c, g.text) > g.seen
  return serverCopies({ ...c, messages: c.messages.filter(row =>
    typeof row.seq === 'number' && row.seq > g.seq0) }, g.text, true) > g.queuedSeen
}

export interface Convo {
  shellOutput?: ShellOutputFrame | null
  toolTokens?: Record<string, ToolTokenCount>
  chat: ChatPayload | null
  /** the server's live tail (chat.live), mirrored here so a render need not
   *  reach through a nullable payload. NOT accumulated locally — P2: the
   *  server owns it, sweeps it against the transcript, and hands back the
   *  survivors, so every view shows the same list by construction. */
  live: LiveRow[]
  /** optimistic sent-message ghosts, until the server copy lands */
  pending: PendingGhost[]
  draft: string
  draftOrder?: number
  draftEventId?: string
  draftReplyQuote?: string
  thinking: string
  thinkingOrder?: number
  thinkingEventId?: string
  thinkingReplyQuote?: string
  /** elapsed seconds while thinking is in progress; null = not thinking */
  thinkSecs: number | null
  win: number
  loadingOlder: boolean
  /** Last history request failed; visible desks retry it every five seconds. */
  olderError: boolean
  retryingHistory: boolean
  paged?: boolean
  /** a fetch has completed at least once — the first load always sticks */
  loaded: boolean
}

const BLANK: Convo = {
  chat: null, live: [], pending: [], draft: '', thinking: '',
  thinkSecs: null, win: CHAT_WINDOW, loadingOlder: false, olderError: false, retryingHistory: false,
  loaded: false,
}

type HistoryRetry = { kind: 'initial' | 'refresh' } | { kind: 'page'; before: string; rows: number }
  | { kind: 'growth'; win: number }

interface Entry {
  /** The desks showing this transcript whose reader is NOT following the live end. Each desk reports itself
   *  through setFollowing; none means every reader follows. While any reads, nothing is taken from under them: the
   *  transcript is retained (`paged`), a transcript at PAGED_CAP loses its NEWEST rows (boundTranscript), and the
   *  window does not collapse (collapseWindow). It was one flag per agent, which the last desk to scroll overwrote:
   *  a desk that followed could take the rows a second desk on the same agent was reading. */
  readers?: Set<unknown>
  /** rows held when the last history page settled: what the desk's viewport fill needed (4.8.1 item 7) */
  filled?: number
  outputAt?: number
  tokenAt?: number
  historyRetry?: HistoryRetry
  historyTimer?: ReturnType<typeof setTimeout>
  eventDriven?: boolean
  refreshAgain?: boolean
  assistantRows: Map<string, ChatMessage>
  /** delta frames whose base revision has not arrived yet, per assistant id
   *  (bounded); chained as soon as a frame or a fetch supplies the base */
  assistantGaps: Map<string, ChatMessage[]>
  assistantNative: Set<string>
  committedRows: Map<string, ChatMessage>
  orderedStream?: boolean
  writingVersion?: number
  /** Monotonic per-entry WS stream counter: breaks same-millisecond ties
   *  between an in-flight GET /chat snapshot and a WS draft/thought transition. */
  streamVersion?: number
  /** the timer that drops retiring writing rows that no saved chip ever claimed */
  retireTimer?: ReturnType<typeof setTimeout>
  pageInFlight?: boolean
  /** identity of the current older-page request; stale callbacks may not
   * clear a newer request's latch after a reset/remount. */
  pageSerial: number
  /** the reader left history while a page/grow request was in flight — the
   * intent survives the flight and runs at its settle points, and the
   * settling older-page response is DISCARDED rather than allowed to
   * restore the history the reader just left (perf-review round 3). */
  pendingCollapse?: boolean
  /** how many rows the caller that recorded `pendingCollapse` said its
   * viewport was still drawing — see collapseWindow's `keep`. */
  pendingKeep?: number
  /** a WINDOW-GROWTH request for older rows is riding the ordinary refresh.
   * The viewport path (fillViewport -> loadOlder(n, viewport)) does not make
   * its own request: it widens `win` and forces a refresh, so that refresh's
   * outcome is the page's outcome, and it is the only place that can report
   * one (desk-review, third pass).
   *
   * It holds the WINDOW that growth asked for, and only a refresh requested
   * with at least that window may answer it. An ordinary poll already in
   * flight was asked with the old window: it settles first on a busy machine,
   * carries no older rows, and was taken as the growth's empty answer, so
   * every desk showed "couldn't load earlier messages" (docket
   * v3-loading-earlier-agent-messages-fails-couldn-t). */
  growingOlder?: number
  /** canonical map key owning this Entry; callbacks verify it before
   * publishing after a rename or removal. */
  ownerKey: string
  /** increments when the Entry changes identity, invalidating responses that
   * were requested under its former node id. */
  ownerVersion: number
  s: Convo
  subs: Set<() => void>
  beforeOlder: Set<() => void>
  historyFetches: Map<string, Promise<ChatPayload>>
  thinkT0: number          // 0 = not thinking (the single is-thinking truth)
  clock: ReturnType<typeof setInterval> | null
  /** The live scaffolding is SUPERSEDED but not yet replaced. Set when the
   *  durable event arrives, cleared by the fetch that carries the durable row
   *  — never before it, which is the whole point (see ingestStream). */
  staleDraft: boolean
  staleThink: boolean
  /** when the scaffolding was superseded. A fetch may only retire it if that
   *  fetch STARTED after this moment — one already in flight when the event
   *  fired returns a payload from before the durable row existed, and honouring
   *  it would reopen the very gap this closes. */
  staleAt: number
  /** when a delta/thinking last extended the scaffolding. A payload may only
   *  declare that scaffolding stale if the request went out AFTER it — one
   *  already in flight describes a world from before the stream started. */
  streamAt: number
  /** THE EPOCH THE CURRENT DRAFT BEGAN IN — the payload token that was on
   *  screen when the first delta of this draft arrived (`draft_epoch`).
   *
   *  This is the draft's retirement carried as STATE rather than as an event.
   *  `staleDraft` only ever becomes true because a `text` frame or a
   *  `turn_done` pulse ARRIVED, so a dropped frame left the reply on screen
   *  twice until the turn ended — for every provider, and permanently for the
   *  antigravity lane, which emitted no frame at all until 2026-09-04. The
   *  server advances this token whenever a turn's streamed text becomes
   *  durable, so an ordinary poll now carries the same news.
   *
   *  null = no baseline yet (no payload had loaded when the draft started), so
   *  the epoch cannot retire it and the frame path stands alone until the next
   *  fetch sets one — the same "unknown means cannot retire yet" rule
   *  UNKNOWN_SEQ uses for ghosts. */
  /** HOW MANY HANDOVERS THIS DESK HAS SEEN, against how many the server has
   *  made. The server counts every time a turn's streamed text becomes durable
   *  (`supervisor._text_became_durable`); this counts the `text` frames that
   *  announced them. If the server's count is ahead while a draft is on
   *  screen, this desk MISSED a handover — the draft is superseded, frame or
   *  no frame, and retires on the next ordinary poll.
   *
   *  Counting the same events on both sides is what makes this immune to poll
   *  timing, and two simpler rules were tried and are wrong:
   *    · capturing the epoch when the draft STARTS reads a payload that may be
   *      a poll old, so a message that went durable just before would look like
   *      news about this draft and blank a reply still being typed;
   *    · re-syncing on the first payload after the draft starts adopts the very
   *      handover it needed to notice, and never retires anything.
   *  A GAP is worse than the double (D-50), and only the count avoids both. */
  textSeen: number
  /** the server process the count belongs to. It counts in memory, so a
   *  restart puts it back to 0 — comparing across that would compare two
   *  different sequences. A changed boot half re-syncs instead of deciding. */
  epochBoot: string | null
  /** debounce for the post-event refetch */
  nudge: ReturnType<typeof setTimeout> | null
  poll: ReturnType<typeof setTimeout> | null
  inflight: boolean
  /** Every outstanding fetch, including older requests superseded by a
   * forced refresh. The newest-request latch alone is not a retention guard. */
  requests: number
  /** Monotonic request identity. Only the newest issued request clears the
   *  in-flight latch; response freshness is measured at installation. */
  requestSerial: number
  /** when the in-flight fetch STARTED. `inflight` alone cannot be trusted as
   *  a gate: it is cleared by the fetch settling, so a request that never
   *  settles latches it forever (see refreshConvo). */
  inflightAt: number
  /** when the last fetch COMPLETED — a live row may only expire after a fetch
   *  has had the chance to cover it (otherwise the timer races the fetch and
   *  the row vanishes into a gap) */
  fetchedAt: number
  /** Serial of the request whose complete payload is installed. Issuing a
   * newer request does not invalidate an earlier answer. Once the newer
   * answer installs, older answers cannot regress it (even in the same ms). */
  installed: number
  /** an event wanted a refetch while nobody was subscribed. The fetch is
   *  deferred to the next subscribe instead of run blind — a busy 20-agent org
   *  otherwise pays one full `read_chat` per node per event burst with nobody
   *  looking (the poll was mount-gated; the event path wasn't). */
  dirty: boolean
  /** THE LIVE TEXT THIS ENTRY HAS RECEIVED BUT NOT YET PUBLISHED.
   *
   *  Deltas and thinking used to patch the store once per token, and a patch
   *  is a re-render of every desk watching the node. MEASURED on this host
   *  (`tools/run-alloc-probe.mjs`): the string work a token does here is
   *  3.6 KB, and the re-render it triggers is 80–336 KB — so the token path is
   *  about one percent of what a token actually costs and the render is the
   *  other ninety-nine. Tokens therefore accumulate here and publish ONCE per
   *  painted frame (see `queueLive`).
   *
   *  null = nothing buffered. Anything that is not live text flushes this
   *  first, so ordering against durable rows is exactly what it was. */
  live: Partial<Convo> | null
  liveRaf: number | null
  liveTimer: ReturnType<typeof setTimeout> | null
}

const M = new Map<string, Entry>()
// Reconstructible tails only. Active desks, local sends, uncommitted stream
// state and reconciliation rows are never evicted to meet these budgets.
const inactive = new Map<Entry, number>()
const retentionQueue = new Set<Entry>()
const MAX_INACTIVE = 32
const MAX_INACTIVE_BYTES = 8 * 1024 * 1024
let inactiveBytes = 0
let retentionScheduled = false

function removeInactive(e: Entry): void {
  const bytes = inactive.get(e)
  if (bytes !== undefined) { inactiveBytes -= bytes; inactive.delete(e) }
}

function protectedConvo(e: Entry): boolean {
  return Boolean(e.subs.size || e.requests || e.inflight || e.pageInFlight
    || e.pendingCollapse || e.growingOlder !== undefined || e.s.loadingOlder
    || e.s.pending.length || e.s.draft || e.s.thinking || e.thinkT0
    || e.live || e.liveRaf !== null || e.liveTimer
    || e.assistantRows.size || e.committedRows.size
    || e.s.chat?.busy || e.s.chat?.responding || e.s.chat?.queued
    || e.s.chat?.mail_pending || e.s.chat?.pending_mail?.length
    || e.poll || e.nudge || e.clock)
}

/** Classify after the synchronous operation finishes: entry() callers often
 * install pending/live state next. Never evict halfway through that write. */
function retainConvo(e: Entry): void {
  removeInactive(e)
  retentionQueue.add(e)
  if (retentionScheduled) return
  retentionScheduled = true
  queueMicrotask(() => {
    retentionScheduled = false
    for (const candidate of retentionQueue) {
      if (M.get(candidate.ownerKey) !== candidate || protectedConvo(candidate)) continue
      // A serialized UTF-16 budget, not a JavaScript heap measurement. The
      // other retained maps are empty for an eligible entry by construction.
      const bytes = JSON.stringify([candidate.s, [...candidate.assistantNative]]).length * 2
      inactive.set(candidate, bytes)
      inactiveBytes += bytes
    }
    retentionQueue.clear()
    while (inactive.size > MAX_INACTIVE || inactiveBytes > MAX_INACTIVE_BYTES) {
      const oldest = inactive.keys().next().value!
      removeInactive(oldest)
      // A later operation may have made it active before this drain.
      if (M.get(oldest.ownerKey) === oldest && !protectedConvo(oldest)) {
        oldest.ownerVersion++
        M.delete(oldest.ownerKey)
      }
    }
  })
}
// '/' cannot appear in a slug or node id (both are slugify()'d to [a-z0-9-]),
// so the key is unambiguous — and greppable in a debug dump, which a
// lookalike separator would not be.
const key = (slug: string, nid: string) => `${slug}/${nid}`

/** Preserve the in-memory conversation while a node's full identity is
 * renamed. Views may remount because their React key follows the node id;
 * moving the existing entry keeps fetched detail, pending rows and the
 * thinking state attached to the renamed agent. */
export function renameConvo(slug: string, from: string, to: string): void {
  if (!from || !to || from === to) return
  const oldKey = key(slug, from), newKey = key(slug, to)
  const old = M.get(oldKey)
  if (!old) return
  cancelHistoryRetry(old)
  removeInactive(old)
  // Existing callbacks capture this Entry, so moving it is safe without a
  // name-based alias. Cancel callbacks that only captured the old key; a new
  // subscription will arm the same Entry under its canonical key.
  if (old.poll) { clearTimeout(old.poll); old.poll = null }
  if (old.nudge) { clearTimeout(old.nudge); old.nudge = null }
  // carry buffered tokens across the move without notifying — it is the same
  // conversation either side of a rename, so the words the agent had already
  // streamed must survive it, but see `adoptLive` for why publishing them
  // here is what would lose the whole conversation.
  adoptLive(old)
  stopClock(old)
  old.inflight = false
  old.requestSerial++
  const replaced = M.get(newKey)
  if (replaced && replaced !== old) {
    // A live/loaded destination is a distinct identity (for example, a new
    // A hired after A→B). Preserve it and invalidate the old callbacks rather
    // than allowing a later B→A event to overwrite that new conversation.
    // Pulse-created placeholders have no subscribers and are still safe to
    // replace below.
    if (replaced.subs.size || replaced.s.loaded || replaced.inflight) {
      M.delete(oldKey)
      return
    }
    if (replaced.poll) { clearTimeout(replaced.poll); replaced.poll = null }
    cancelHistoryRetry(replaced)
    if (replaced.nudge) { clearTimeout(replaced.nudge); replaced.nudge = null }
    cancelLive(replaced)
    stopClock(replaced)
    removeInactive(replaced)
  }
  old.ownerKey = newKey
  old.ownerVersion++
  M.set(newKey, old)
  M.delete(oldKey)
  retainConvo(old)
}

/** Forget a genuinely removed node and stop callbacks owned by its Entry. */
export function dropConvo(slug: string, nid: string): void {
  const target = key(slug, nid)
  const old = M.get(target)
  if (!old) return
  cancelHistoryRetry(old)
  removeInactive(old)
  if (old.poll) { clearTimeout(old.poll); old.poll = null }
  if (old.nudge) { clearTimeout(old.nudge); old.nudge = null }
  cancelLive(old)
  stopClock(old)
  old.inflight = false
  old.requestSerial++
  M.delete(target)
}

function entry(k: string): Entry {
  let e = M.get(k)
  if (!e) {
    e = { assistantRows: new Map(), assistantGaps: new Map(), assistantNative: new Set(), committedRows: new Map(), ownerKey: k, ownerVersion: 0, s: BLANK, subs: new Set(), beforeOlder: new Set(), historyFetches: new Map(), thinkT0: 0, clock: null, nudge: null,
          textSeen: 0, epochBoot: null,
          live: null, liveRaf: null, liveTimer: null,
          staleDraft: false, staleThink: false, staleAt: 0, streamAt: 0, streamVersion: 0,
          poll: null, inflight: false, requests: 0, requestSerial: 0, inflightAt: 0, fetchedAt: 0,
          installed: 0, dirty: false, pageSerial: 0 }
    M.set(k, e)
  }
  retainConvo(e)
  return e
}

/** Patch and notify. The snapshot identity changes ONLY on a real change, which
 *  is what useSyncExternalStore requires to avoid an infinite render loop. */
/** Rig/test-only trace (inert unless a function is installed at globalThis.__ORGTREE_CONVO_TRACE__): reports every store write that
 *  changes the set of tool_writing rows, with the caller stack, so a one-frame drop of the live writing row can be attributed. */
function traceWriting(e: Entry, p: Partial<Convo>): void {
  const hook = (globalThis as { __ORGTREE_CONVO_TRACE__?: (entry: unknown) => void }).__ORGTREE_CONVO_TRACE__
  if (typeof hook !== 'function' || !('chat' in p)) return
  const ids = (c: Convo['chat'] | undefined) => (c?.transient ?? []).filter(r => r.kind === 'tool_writing').map(r => r.tool_id ?? r.event_id)
  const before = ids(e.s.chat), after = ids(p.chat)
  if (before.join('|') === after.join('|')) return
  hook({ at: performance.now(), key: e.ownerKey, before, after, version: e.writingVersion ?? 0, ordered: !!e.orderedStream,
    stack: (new Error().stack ?? '').split(/\r?\n/).slice(2, 7).map(l => l.trim()) })
}
function patchEntry(e: Entry, p: Partial<Convo>, ownerVersion = e.ownerVersion): void {
  if (M.get(e.ownerKey) !== e || ownerVersion !== e.ownerVersion) return
  let changed = false
  for (const [f, v] of Object.entries(p)) {
    if (e.s[f as keyof Convo] !== v) { changed = true; break }
  }
  if (!changed) return
  if (e.subs.size) noteStallTrigger('transcript')
  traceWriting(e, p)
  e.s = { ...e.s, ...p }
  e.subs.forEach((cb) => cb())
  retainConvo(e)
}

function patch(k: string, p: Partial<Convo>): void {
  patchEntry(entry(k), p)
}

/** A live-tail gap fill and a reader's older-page request can meet at the same
 * cursor. Share that request too, rather than fetching the same page twice. */
function fetchHistory(e: Entry, slug: string, nid: string, rows: number, before: string): Promise<ChatPayload> {
  const page = `${e.ownerVersion}:${before}`
  const pending = e.historyFetches.get(page)
  if (pending) return pending
  const request = getChat(slug, nid, rows, before).finally(() => {
    if (e.historyFetches.get(page) === request) e.historyFetches.delete(page)
  })
  e.historyFetches.set(page, request)
  return request
}

function cancelHistoryRetry(e: Entry): void {
  if (e.historyTimer !== undefined) clearTimeout(e.historyTimer)
  e.historyTimer = undefined
  e.historyRetry = undefined
  patchEntry(e, { retryingHistory: false, olderError: false })
}

/** One retry owner per conversation, only while at least one desk is shown.
 * Keep the failed cursor/window: a retry must not expand a different page. */
function retryHistory(e: Entry, slug: string, nid: string, retry: HistoryRetry, failed = true): void {
  if (!e.subs.size) return
  if (e.historyTimer !== undefined) clearTimeout(e.historyTimer)
  e.historyRetry = retry
  patchEntry(e, { olderError: failed, retryingHistory: failed })
  const version = e.ownerVersion
  e.historyTimer = setTimeout(() => {
    e.historyTimer = undefined
    if (M.get(e.ownerKey) !== e || e.ownerVersion !== version || !e.subs.size
      || e.historyRetry !== retry) return
    if (retry.kind === 'page') {
      if (!loadOlder(slug, nid, retry.rows) && e.historyRetry === retry) retryHistory(e, slug, nid, retry, failed)
    } else {
      if (e.inflight) { retryHistory(e, slug, nid, retry, failed); return }
      if (retry.kind === 'growth') {
        e.beforeOlder.forEach(prepare => prepare())
        e.growingOlder = retry.win
        patchEntry(e, { loadingOlder: true })
      }
      if (retry.kind === 'refresh') {
        e.beforeOlder.forEach(prepare => prepare())
        patchEntry(e, { loadingOlder: true })
      }
      void refreshConvo(slug, nid)
    }
  }, HISTORY_RETRY_MS)
}

// ------------------------------------------------------------- live text
/** One flush per painted frame, and the fallback's period is one frame too:
 *  whichever timing source is alive wins, and at 60 Hz they are the same
 *  16 ms, so the fallback costs nothing when it is not needed. */
const LIVE_FLUSH_MS = 16

/** PUBLISH THE BUFFERED TOKENS. Safe to call at any time, including on an
 *  entry that has since been renamed or dropped — `patchEntry` refuses a
 *  write whose Entry no longer owns its key. */
function flushLive(e: Entry): void {
  if (e.liveRaf !== null) { cancelAnimationFrame(e.liveRaf); e.liveRaf = null }
  if (e.liveTimer) { clearTimeout(e.liveTimer); e.liveTimer = null }
  const p = e.live
  if (!p) return
  e.live = null
  patchEntry(e, p)
}

/** Discard the buffer unpublished — for a node that is going away or whose
 *  content is being reset. Publishing there would write a dead node's words
 *  into a view that has moved on. */
function cancelLive(e: Entry): void {
  if (e.liveRaf !== null) { cancelAnimationFrame(e.liveRaf); e.liveRaf = null }
  if (e.liveTimer) { clearTimeout(e.liveTimer); e.liveTimer = null }
  e.live = null
}

/** KEEP THE WORDS, DO NOT NOTIFY — for a rename.
 *
 *  A rename is the one case where publishing normally is wrong. The Entry is
 *  about to move to a new key and the views watching the old one remount,
 *  because their React key follows the node id. `patchEntry` notifies
 *  synchronously but React re-reads on its own schedule, so a notification
 *  fired here lands AFTER the move: the view re-runs `useConvo(slug, oldId)`,
 *  finds the fresh blank Entry that now sits under the old key, and blanks
 *  itself — the renamed desk loses the conversation it just had (convo §5.2).
 *  So the buffered text is merged into the snapshot and the notification is
 *  left to whatever re-renders the view next, which a rename always does. */
function adoptLive(e: Entry): void {
  if (e.liveRaf !== null) { cancelAnimationFrame(e.liveRaf); e.liveRaf = null }
  if (e.liveTimer) { clearTimeout(e.liveTimer); e.liveTimer = null }
  if (!e.live) return
  e.s = { ...e.s, ...e.live }
  e.live = null
}

/** Buffer live text and schedule the flush.
 *
 *  ⚠ TWO TIMERS, RACED, FIRST ONE WINS — and that is not belt and braces, it
 *  is the only way this stays live in the window the user is actually looking
 *  at. `requestAnimationFrame` stops when ITS window is occluded or
 *  minimised, and a pinned desk pops out into a second native window that can
 *  be visible while the opener is not: rAF alone would freeze the popout's
 *  stream. Chromium throttles background timers the other way, to about 1 Hz,
 *  so a timer alone would make a backgrounded-but-watched surface chunky.
 *  Either source firing publishes, so the stream stalls only when both are
 *  asleep — a surface that is neither painting nor timing, and has nothing on
 *  screen to be late for. */
function queueLive(e: Entry, p: Partial<Convo>): void {
  e.live = e.live ? { ...e.live, ...p } : p
  if (e.liveRaf !== null || e.liveTimer) return
  const owner = e.ownerVersion
  const fire = () => { if (e.ownerVersion === owner) flushLive(e); else {
    e.live = null; e.liveRaf = null; e.liveTimer = null } }
  if (!drawnBySoftware()) e.liveRaf = requestAnimationFrame(fire)
  e.liveTimer = setTimeout(fire, drawnBySoftware() ? STEP_MS : LIVE_FLUSH_MS)
}

/** What the next token must build on: the buffer if one is waiting, the
 *  store if not. Reading `e.s` alone would drop every token still in the
 *  buffer and the draft would visibly rewind. */
function liveBase(e: Entry, field: 'draft' | 'thinking', stale: boolean): string {
  if (stale) return ''
  const pending = e.live?.[field]
  return typeof pending === 'string' ? pending : (e.s[field] ?? '')
}

function liveField<K extends keyof Convo>(e: Entry, field: K): Convo[K] {
  return (e.live && field in e.live ? e.live[field] : e.s[field]) as Convo[K]
}

/** The reader LEFT HISTORY — back at the live tail (re-stuck scroll, the
 *  jump-to-bottom button) or the last view unmounting. The expanded window
 *  belongs to the history visit that asked for it: without this, one deep
 *  scroll left every later 2.5 s poll re-projecting and re-shipping
 *  thousands of rows for as long as the entry lived (perf-redesign
 *  2026-09-12, REPORT.md #10; perf-review round 2 pinned the mounted case).
 *  The next fetch returns to the small tail; scrolling up again pages the
 *  history back in exactly like a cold visit.
 *
 *  ⚠ `keep` IS WHAT THE VISIBLE DESK STILL NEEDS, and it is the difference
 *  between narrowing a poll window and yanking rows out from under a reader.
 *  This used to collapse to CHAT_WINDOW — EIGHT rows — no matter how tall the
 *  desk was. On a tall pinned desk showing ~24 rows, that discarded two
 *  thirds of what was on screen: the transcript visibly collapsed to the last
 *  handful of events and the viewport jumped, then `fillViewport` paged the
 *  very same rows straight back in and it jumped again (user report
 *  2026-09-12: "sending a message collapses visible history for a split
 *  second", "on a tall pinned Desk the view jumps upward substantially, then
 *  comes back down"). The caller measures its own viewport and says how many
 *  rows it is actually drawing; nothing below that is ever dropped.
 *
 *  The performance win is untouched. What made polls expensive was an
 *  UNBOUNDED window — the full depth of a history visit, thousands of rows.
 *  Bounding it to the two screens the desk renders is the same order of cost
 *  as the old floor and is what the desk would immediately re-fetch anyway. */
const ANY_VIEWER = {}
/** A desk tells the store whether ITS reader follows the live end. `viewer` is that desk (any value of its own);
 *  a desk that goes away says `true`. Several desks can show one agent (its card, a pin, a pop-out, the Attention
 *  desk), and the transcript is trimmed and collapsed only while every one of them follows.
 *  A reader keeps the rows above them from the moment they leave the live end: the transcript is retained from
 *  then on, as it is once an older page was read (`paged`), instead of sliding with the live window. It used to
 *  slide until the reader's scrolling reached the paging band, and a burst could take the row under their eyes. */
export function setFollowing(slug: string, nid: string, following: boolean, viewer: unknown = ANY_VIEWER): void {
  const e = M.get(key(slug, nid))
  if (!e) return
  const readers = e.readers ??= new Set()
  if (following) { readers.delete(viewer); return }
  readers.add(viewer)
  if (e.s.chat && !e.s.paged) patchEntry(e, { paged: true })
}

export function collapseWindow(slug: string, nid: string, keep = CHAT_WINDOW): void {
  const e = M.get(key(slug, nid))
  if (!e) return
  // the window belongs to whoever still reads it: it collapses when the last reader on this agent is back at the
  // live end (each desk says so through setFollowing before it asks for this)
  if (reading(e)) return
  if (e.historyRetry?.kind !== 'initial') cancelHistoryRetry(e)
  if (e.s.loadingOlder || e.pageInFlight) {
    // mid-flight: record the intent instead of dropping it (perf-review
    // round 3 — a dropped intent left the expanded window polling
    // thousands of rows forever). The flight's settle points run it.
    // The largest `keep` asked for wins: a later caller must never shrink
    // what an earlier one said it was still drawing.
    e.pendingCollapse = true
    e.pendingKeep = Math.max(e.pendingKeep ?? 0, keep)
    return
  }
  e.pendingCollapse = false
  const floor = Math.max(CHAT_WINDOW, Math.ceil(keep) || 0, e.pendingKeep ?? 0)
  e.pendingKeep = undefined
  if (e.s.win <= floor && !e.s.paged) return
  // what a page of this visit filled belongs to the visit: the next time the transcript is retained (a reader
  // leaving the live end retains it with no page at all) the bound must not be an older visit's
  e.filled = undefined
  const tail = e.s.chat ? retainTail(e.s.chat, floor) : null
  // stream commits older than the tail we keep are no longer wanted: left in
  // the map they are spliced back into every merge until a page confirms them
  const from = tail?.messages[0]?.seq
  if (typeof from === 'number') for (const [id, row] of e.committedRows) if (typeof row.seq === 'number' && row.seq < from) e.committedRows.delete(id)
  patchEntry(e, {
    win: floor, paged: false,
    ...(tail ? { chat: tail } : {}),
  })
  e.dirty = true
  void refreshConvo(slug, nid, { force: true })
}

// ------------------------------------------------------------------ the hook
export function useConvo(slug: string, nid: string, ownerWindow?: Window | null,
                         beforeOlder?: () => void, visible = true): Convo {
  const k = key(slug, nid)
  const recordContext = useContext(OrgRecordContext)
  const eventDriven = recordContext?.slug === slug
  const sub = useCallback((cb: () => void) => {
    if (!visible) return () => {}
    const e = entry(k)
    e.eventDriven = eventDriven
    if (eventDriven && e.poll) { clearTimeout(e.poll); e.poll = null }
    e.subs.add(cb)
    if (beforeOlder) e.beforeOlder.add(beforeOlder)
    // the engine streams this node's tokens only to windows in its room
    const unwatch = watchNode(slug, nid)
    beat(k, slug, nid)          // someone is watching -> keep it fresh
    // an event marked this node stale while nobody was looking — settle the
    // deferred refetch now, immediately, not on the next heartbeat tick
    if (e.dirty) { e.dirty = false; void refreshConvo(slug, nid, { force: true }) }
    // the thinking clock parks while unwatched (see startClock) — resume it
    if (e.thinkT0) startClock(k, e)
    return () => {
      unwatch()
      e.subs.delete(cb)
      if (beforeOlder) e.beforeOlder.delete(beforeOlder)
      if (!e.subs.size) {
        e.readers?.clear()
        e.filled = undefined
        cancelHistoryRetry(e)
        // A page belonging to a closed visit must not land in a reopened desk.
        e.pageSerial++
        e.pageInFlight = false
        e.growingOlder = undefined
        e.pendingCollapse = false
        e.pendingKeep = undefined
        e.s = { ...e.s, loadingOlder: false }
        if (e.poll) { clearTimeout(e.poll); e.poll = null }
        // nobody is rendering thinkSecs — stop patching it at 1 Hz. thinkT0
        // stays set, so a resubscribe resumes with the true elapsed time.
        stopClock(e)
        if (e.s.paged && e.s.chat) {
          // …and the WINDOW resets with the paging (perf-redesign
          // 2026-09-12, REPORT.md #10): `win` only ever grew, so a deep
          // history scroll left every later 2.5 s poll re-projecting and
          // re-shipping thousands of rows for as long as the entry lived.
          // The expanded window belongs to the viewing session that asked
          // for it; the next mount starts at the tail again.
          e.s = { ...e.s, paged: false, win: CHAT_WINDOW, chat: retainTail(e.s.chat, CHAT_WINDOW) }
          e.dirty = true
        } else if (e.s.win > CHAT_WINDOW) {
          e.s = { ...e.s, win: CHAT_WINDOW }
          e.dirty = true
        }
      }
      retainConvo(e)
    }
  }, [k, slug, nid, eventDriven, beforeOlder, visible])
  useEffect(() => {
    if (!eventDriven || !visible) return
    const focus = () => { void refreshConvo(slug, nid) }
    const owner = ownerWindow ?? window
    owner.addEventListener('focus', focus)
    // ingestStream/ingestPulse already consume these frames once per node.
    // Panel invalidation also fires for every token; subscribing here turned
    // token streaming into an unbounded HTTP loop in record mode.
    return () => { owner.removeEventListener('focus', focus) }
  }, [slug, nid, eventDriven, ownerWindow, visible])
  const snap = useCallback(() => entry(k).s, [k])
  return useSyncExternalStore(sub, snap, snap)
}

/** The newest N transcript rows `serverCopies` counts within.
 *
 *  It is a NEWEST-n slice rather than the whole payload on purpose: paging
 *  older messages in (`loadOlder`) prepends rows, and a window measured from
 *  the end is immune to that, while counting the whole payload would let an
 *  ancient identical message drift into view and graduate a live ghost early —
 *  a GAP, the failure direction this system refuses.
 *
 *  ⚠ It was 20, which is smaller than a real turn. Measured over 94 real
 *  transcripts (2026-08-04): consecutive user messages are typically 5
 *  rendered rows apart, but the p90 is 14 and the maximum 138 — a tool-heavy
 *  turn buries the user's own message deeper than 20 rows in one go. Once the
 *  copy is out of the window the count can never rise again, so the ghost is
 *  stranded FOREVER and the message renders twice for the rest of the session.
 *  200 covers the measured maximum with room to spare. */
const COPIES_WINDOW = 200
/** How much of a ghost's text has to be found. Bounded because the server
 *  TRUNCATES pending bodies (`node_chat` shrinks them in tiers as the queue
 *  grows: 2000 / 800 / 250 chars) — a full-length needle can never occur in a
 *  truncated haystack, so
 *  a long message's ghost never graduated against `pending_mail` and sat on
 *  screen beside its own pending bubble until the transcript caught up, or for
 *  ever if the agent was frozen/archived/queued (measured 2026-08-04 on a
 *  ~10 kB message). Must stay well under the server's smallest body cap. */
const COPIES_NEEDLE = 200

/** how many copies of `text` the server is currently showing — the mailbox and
 *  the transcript both count, since a message passes through them in order */
function serverCopies(c: ChatPayload | null, text: string, entireWindow = false): number {
  if (!c) return 0
  const needle = text.slice(0, COPIES_NEEDLE)
  return (entireWindow ? c.messages : c.messages.slice(-COPIES_WINDOW))
    .filter((m) => m.role === 'user' && m.segments === undefined && (m.text || '').includes(needle)).length
    + (c.pending_mail ?? []).filter((m) => decodeEventRow(m, 'operator').kind === 'legacy' && (m.body || '').includes(needle)).length
}

/** A single current payload can carry a mail in the queue, transcript or live log. */
function serverMailIds(c: ChatPayload | null): Set<string> {
  const ids = new Set<string>()
  if (!c) return ids
  const profile = 'operator'
  for (const row of [...c.messages, ...(c.live ?? [])]) {
    for (const id of segmentMailIds(row.segments, profile)) ids.add(id)
  }
  for (const row of c.pending_mail ?? []) {
    if (row.id && decodeEventRow(row, profile).kind === 'known') ids.add(row.id)
  }
  return ids
}

/** Every composer-minted submission name this payload shows a durable copy
 *  of — the same three carriers serverMailIds reads (queue, transcript,
 *  live log), keyed by `client_op` instead of the server's mail id. A ghost
 *  carrying one of these has been superseded by the copy the server is
 *  already showing, whether or not its own POST has answered yet. No decode
 *  gate on the pending rows: the op is this client's own minted string, and
 *  its presence on a server row IS the recognition (a mail id, by contrast,
 *  is only trustworthy on a row whose event validates). */
function serverOpIds(c: ChatPayload | null): Set<string> {
  const ops = new Set<string>()
  if (!c) return ops
  const profile = 'operator'
  for (const row of [...c.messages, ...(c.live ?? [])]) {
    for (const op of segmentClientOps(row.segments, profile)) ops.add(op)
  }
  for (const row of c.pending_mail ?? []) {
    if (typeof row.client_op === 'string' && row.client_op) ops.add(row.client_op)
  }
  return ops
}

/** A steer frame can carry the complete, already-saved transcript row.
 * Install it through the same message list as polling, then retain it across
 * stale fetches until the fetched range contains its durable identity. */
function mergeCommitted(e: Entry, c: ChatPayload, fetched?: ReadonlyMap<string | undefined, ChatMessage>): ChatPayload {
  // Poll-only delivery needs the same queue/transcript reconciliation as a
  // streamed commit. Otherwise a stale pending row briefly duplicates its
  // already-visible transcript row when no steer frame was received.
  const ids = new Set(c.messages.map(row => row.row_id ?? row.event_id))
  const native = new Set(c.messages.filter(row => !row.assistant_pending).flatMap(assistantIds))
  for (const id of native) e.assistantNative.add(id)
  for (const [id] of e.assistantRows) if (e.assistantNative.has(id)) e.assistantRows.delete(id)
  const combined = c.messages.filter(row => !row.assistant_pending
    || !assistantIds(row).some(id => e.assistantNative.has(id)))
  for (const row of e.assistantRows.values()) {
    const index = combined.findIndex(existing => !!existing.ts && !!row.ts &&
      (existing.ts > row.ts || (existing.ts === row.ts && existing.assistant_order !== undefined
        && row.assistant_order !== undefined && existing.assistant_order > row.assistant_order)))
    combined.splice(index < 0 ? combined.length : index, 0, row)
  }
  const messages = mergeAssistantRows(combined)
  const oldest = c.messages.find(row => typeof row.seq === 'number')?.seq
  for (const [id, row] of e.committedRows) {
    if (ids.has(id)) {
      const index = messages.findIndex(existing => (existing.row_id ?? existing.event_id) === id)
      if (index >= 0 && (row.convo_revision ?? 0) > (messages[index]!.convo_revision ?? 0)) messages[index] = row
      // Only the actual HTTP page confirms a commit. Rows retained from the
      // current view during an incremental merge are not server acknowledgments.
      const confirmed = fetched?.get(id)
      if (confirmed && (confirmed.convo_revision ?? 0) >= (row.convo_revision ?? 0)) e.committedRows.delete(id)
      continue
    }
    // ⚠ A COMMIT BELOW THE PAYLOAD'S OLDEST ROW IS DROPPED (bug 4.5.6-alpha.2
    // 2026-11-06, historycursor.test.tsx). Spliced in, it put the transcript
    // below its own `before` cursor, so every older page held nothing older
    // than the oldest row and retried for ever; and no tail fetch ever
    // confirms it. Its durable copy comes back when paging reaches it.
    if (c.has_older && typeof oldest === 'number' && typeof row.seq === 'number' && row.seq < oldest) {
      e.committedRows.delete(id)
      continue
    }
    const index = messages.findIndex(existing => row.seq !== undefined && existing.seq !== undefined
      ? existing.seq > row.seq : !!existing.ts && !!row.ts && existing.ts > row.ts)
    messages.splice(index < 0 ? messages.length : index, 0, row)
  }
  // A cursor response may call a row "new" that the stream already installed.
  // The incremental merge appends fetched additions after its retained tail;
  // put these Rust rows back in transcript sequence order before publishing.
  if (e.orderedStream) {
    // Sort transcript anchors, carrying their following sequence-less rows
    // with them. Leading ghosts/cards stay leading; no mixed comparator.
    const leading: ChatMessage[] = []
    const groups: { seq: number; rows: ChatMessage[] }[] = []
    for (const row of messages) {
      if (row.seq !== undefined) groups.push({ seq: row.seq, rows: [row] })
      else (groups.at(-1)?.rows ?? leading).push(row)
    }
    groups.sort((a, b) => a.seq - b.seq)
    messages.splice(0, messages.length, ...leading, ...groups.flatMap(group => group.rows))
  }
  const mailIds = new Set([
    ...messages.flatMap(row => [...segmentAllMailIds(row.segments, 'operator')]),
    ...(c.live ?? []).flatMap(row => [...segmentAllMailIds(row.segments, 'operator')]),
  ])
  return { ...c, messages: uniqueFileCards(messages), pending_mail: (c.pending_mail ?? []).filter(row => !row.id || !mailIds.has(row.id)) }
}

// -------------------------------------------------------------------- fetch
/** Refresh a node's transcript. Concurrent calls collapse into the in-flight
 *  one — several views, several triggers, ONE request. */
export function refreshConvo(slug: string, nid: string,
                              opts: { force?: boolean } = {}): Promise<void> {
  const k = key(slug, nid)
  const e = entry(k)
  // Heartbeats and stream events must not bypass a history retry's five-second
  // delay. Cursor-page retries can still receive unrelated live-tail updates.
  if (e.historyTimer !== undefined && e.historyRetry?.kind !== 'page') return Promise.resolve()
  const ownerVersion = e.ownerVersion
  // ⚠ `inflight` is a LATCH, and a latch needs a way out that does not depend
  // on the thing it is waiting for. It is cleared only by the fetch settling,
  // so a request that never settles — the backend accepting the connection and
  // then going quiet — used to hold it true for the life of the tab: every
  // later beat() tick called this, took the early return, and the desk stopped
  // updating entirely while a just-sent message sat unconfirmed at the bottom,
  // unable to graduate (no payload) or retire (no error). Recovering needed a
  // page reload (user report 2026-08-10). api.ts now bounds the request, which
  // is the real fix; this is the belt to that pair of braces, because "the
  // request always settles" is exactly the assumption that just failed.
  const now = Date.now()
  const historyFetch = !e.s.loaded || e.growingOlder !== undefined || e.historyRetry?.kind === 'refresh'
  if (e.inflight && (historyFetch || ((!opts.force || e.eventDriven) && now - e.inflightAt < STALL_MS))) {
    if (e.eventDriven || historyFetch) e.refreshAgain = true
    return Promise.resolve()
  }
  e.inflight = true
  e.requests++
  const requestSerial = ++e.requestSerial
  e.inflightAt = now
  const startedAt = now
  const writingVersion = e.writingVersion ?? 0
  const streamVersion = e.streamVersion ?? 0
  const ownsRequest = (): boolean =>
    M.get(e.ownerKey) === e && e.ownerVersion === ownerVersion
  // Issuing another fetch cannot invalidate a usable response: a busy stream
  // can issue faster than the backend answers, starving the view forever.
  const stillFreshest = (): boolean => ownsRequest() && requestSerial >= e.installed
  const askedWin = e.s.win
  let fetchedHistory = false
  // Is this response the answer to a pending viewport growth? Only if it was
  // asked with the grown window (see Entry.growingOlder). Consumed on use.
  const takeGrowth = (): boolean => {
    // the window shrank under the growth (collapse, last view closed): no
    // response can answer it any more, and a flag left standing would hold
    // `loadingOlder` true and refuse every later page
    if (e.growingOlder !== undefined && e.s.win < e.growingOlder) e.growingOlder = undefined
    if (e.growingOlder === undefined || askedWin < e.growingOlder) return false
    e.growingOlder = undefined
    return true
  }
  // the literal `e.s.win` is pinned by derived.test.tsx ② (this is THE fetch);
  // askedWin was read from it a line above, so the two are the same value
  const after = e.eventDriven && e.growingOlder === undefined ? e.s.chat?.after : undefined
  return getChat(slug, nid, e.s.win, undefined, after).then(async (c) => {
    if (!ownsRequest()) return
    if (!stillFreshest()) return
    const fetchedCommits = new Map([...c.messages, ...(c.message_updates ?? [])]
      .map(row => [row.row_id ?? row.event_id, row]))
    const tailBefore = c.before
    const changedAssistantScope = !!c.assistant_scope && !!e.s.chat?.assistant_scope
      && c.assistant_scope !== e.s.chat.assistant_scope
    const changedConversation = !!c.after_reset || changedAssistantScope || (!!c.conversation_id && !!e.s.chat?.conversation_id
      && c.conversation_id !== e.s.chat.conversation_id)
      || (c.order_epoch !== undefined && e.s.chat?.order_epoch !== undefined
        && c.order_epoch !== e.s.chat.order_epoch)
    // A burst can exceed one viewport between polls. Fill only that new
    // interval before joining it to already loaded history; never silently
    // join two disjoint ranges and make the intervening messages disappear.
    if (!c.incremental && !changedConversation && e.s.paged && e.s.chat?.messages.length && c.messages.length) {
      const previousLast = e.s.chat.messages.filter(row => typeof row.seq === 'number').at(-1)?.seq
      let cursor = c.before
      const visited = new Set<string>()
      while (cursor && typeof previousLast === 'number'
             && typeof c.messages[0]?.seq === 'number' && c.messages[0].seq > previousLast) {
        if (visited.has(cursor) || visited.size >= MAX_PAGING_BATCH) {
          stalledPage(slug, nid, 'burst cursor cycle or page limit')
          throw new Error('Transcript pagination did not advance')
        }
        visited.add(cursor)
        fetchedHistory = true
        const page = await fetchHistory(e, slug, nid, e.s.win, cursor)
        if (!stillFreshest()) return
        if ((page.order_epoch ?? 0) !== (c.order_epoch ?? 0)) throw new Error('Transcript order changed while paging')
        if (!olderPageProgress(c, page) || (page.has_older && (!page.before || page.before === cursor))) {
          stalledPage(slug, nid, 'burst page did not advance')
          throw new Error('Transcript pagination did not advance')
        }
        const ids = new Set(c.messages.map(row => row.row_id ?? row.event_id ?? row.seq))
        // the merged range now starts at this page: its cursor goes with it
        c = { ...c, messages: [...page.messages.filter(row => row.assistant_id
          || !ids.has(row.row_id ?? row.event_id ?? row.seq)), ...c.messages],
          before: page.before, has_older: page.has_older }
        for (const row of page.messages) fetchedCommits.set(row.row_id ?? row.event_id, row)
        cursor = page.before
      }
    }
    if (c.incremental && !changedConversation && e.s.chat) {
      const updates = new Map((c.message_updates ?? []).map(row => [row.row_id ?? row.event_id ?? row.seq, row]))
      const ids = new Set(c.messages.map(row => row.row_id ?? row.event_id ?? row.seq))
      c = { ...c, messages: [...e.s.chat.messages.filter(row => !ids.has(row.row_id ?? row.event_id ?? row.seq))
        .map(row => updates.get(row.row_id ?? row.event_id ?? row.seq) ?? row), ...c.messages],
        before: e.s.chat.before, has_older: e.s.chat.has_older, after: c.after ?? e.s.chat.after }
    }
    // A newly delivered mail can fall behind a burst larger than the
    // viewport. Page just that interval until its actual visible row is found;
    // never dismiss an unseen send merely because its sequence is old.
    let proofCursor = c.before
    const proofVisited = new Set<string>()
    const needsProof = () => {
      const ids = serverMailIds(c)
      const ops = serverOpIds(c)
      const oldest = c.messages[0]?.seq
      return e.s.pending.some(g => !g.failed && !g.cmd
        && !(g.op && ops.has(g.op))
        && (g.mailId ? !ids.has(g.mailId) : !legacyGhostVisible(c, g))
        && typeof oldest === 'number' && g.seq0 !== UNKNOWN_SEQ && oldest > g.seq0)
    }
    while (!changedConversation && proofCursor && needsProof()) {
      if (proofVisited.has(proofCursor) || proofVisited.size >= MAX_PAGING_BATCH) {
        stalledPage(slug, nid, 'proof cursor cycle or page limit')
        break
      }
      proofVisited.add(proofCursor)
      fetchedHistory = true
      const page = await fetchHistory(e, slug, nid, e.s.win, proofCursor)
      if (!stillFreshest()) return
      if ((page.order_epoch ?? 0) !== (c.order_epoch ?? 0)) throw new Error('Transcript order changed while paging')
      if (!olderPageProgress(c, page) || (page.has_older && (!page.before || page.before === proofCursor))) {
        stalledPage(slug, nid, 'proof page did not advance')
        break
      }
      const ids = new Set(c.messages.map(row => row.row_id ?? row.event_id ?? row.seq))
      // ⚠ THE CURSOR GOES WITH THE ROWS (bug 4.5.5 2026-11-05). Keeping the
      // tail's cursor left the transcript starting below its own `before`:
      // every later older page then held only rows already loaded, was judged
      // "did not advance" and retried for ever. See historycursor.test.tsx.
      c = { ...c, messages: [...page.messages.filter(row => row.assistant_id
        || !ids.has(row.row_id ?? row.event_id ?? row.seq)), ...c.messages],
        before: page.before, has_older: page.has_older }
      for (const row of page.messages) fetchedCommits.set(row.row_id ?? row.event_id, row)
      proofCursor = page.before
    }
    // Publish the freshness watermark only after all paging awaits. A newer
    // response still collecting its pages has not installed anything yet.
    if (!stillFreshest()) return
    e.installed = requestSerial
    e.fetchedAt = Date.now()
    if (changedConversation) e.committedRows.clear()
    if (changedAssistantScope) { e.assistantRows.clear(); e.assistantGaps.clear(); e.assistantNative.clear() }
    if (!changedConversation && e.s.paged && e.s.chat && c.messages.length) {
      const first = c.messages[0]!.seq
      const older = e.s.chat.messages.filter(row => typeof row.seq === 'number' && typeof first === 'number' && row.seq < first)
      // the retained history's cursor only when retained rows are the oldest;
      // otherwise this payload (and any pages merged into it) reaches further
      c = { ...c, messages: [...older, ...c.messages],
        ...(older.length ? { before: e.s.chat.before, has_older: e.s.chat.has_older } : {}) }
    }
    // deltas held for a missing base: the fetched pending row may be it
    for (const id of [...e.assistantGaps.keys()]) {
      const fetched = c.messages.find(row => assistantIds(row).includes(id))
      if (!fetched) continue
      const latest = drainAssistantGaps(e, id, fetched)
      if (latest !== fetched) e.assistantRows.set(id, latest)
    }
    c = mergeCommitted(e, c, fetchedCommits)
    // A fetch issued before a stream transition (including within the same ms)
    // may still contain its retired draft/thought. The current accumulators
    // cover the live tail in that case.
    const streamAdvanced = startedAt < e.streamAt || streamVersion !== (e.streamVersion ?? 0)
    if (e.orderedStream && streamAdvanced) c = { ...c,
      transient: e.s.chat?.transient?.filter(r => r.kind === 'tool_writing') ?? [] }
    // Frame order also wins when fetch and stream share one millisecond. And once the websocket has delivered ANY writing list, it is
    // the authority for tool_writing: a snapshot requested after a frame but built before the engine knew of the call carries no such
    // row, and taking the websocket's row away for one render made the transcript dip a frame and bounce the scrollbar (rig-opus).
    // A clear frame (an empty list) still removes the rows.
    if (writingVersion !== (e.writingVersion ?? 0) || (e.orderedStream && (e.writingVersion ?? 0) > 0)) c = { ...c, transient: [
      ...(c.transient ?? []).filter(r => r.kind !== 'tool_writing'),
      ...(e.s.chat?.transient ?? []).filter(r => r.kind === 'tool_writing'),
    ] }
    // A pending ghost graduates once the SERVER'S OWN copy is visible — by
    // CONTAINMENT, not equality, since the turn text is a mail envelope by
    // then. Two things count as visible, and both must, because the message
    // passes through them in order: first it sits in the node's mailbox
    // (`pending_mail`, which the desk renders as a durable pending bubble),
    // then a turn drains it into the transcript. Checking only the transcript
    // left a hole for the whole of CLI startup — the mail was on the server,
    // the ghost had been dropped, and nothing was on screen (user bug
    // 2026-08-03: "the queued preview never shows up while the agent is
    // starting"). Same rule as everywhere else: retire on evidence.
    // a ghost graduates when the server shows MORE copies of its text than it
    // did when the ghost was made — never merely "a copy exists", which an
    // earlier identical message already satisfies
    // AND A COMMAND GHOST RESOLVES ON THE TURN'S END (user bug 2026-09-03:
    // "i sent an invalid command and it got stuck as a permanently
    // undelivered message that i cant cancel").
    //
    // Both graduation routes above are things the SERVER shows. A command
    // shows up in neither unless it ran: it files no `pending_mail` (the
    // command path persists no copy) and it writes no transcript row unless
    // the CLI actually knew the word. orgtree recognises four of its own —
    // /compact and IMMEDIATE_CMDS {context, cost, todos} — and forwards
    // everything else verbatim on the chance that the CLI or the user's own
    // project skills know it. When nothing does, the ghost had no exit at
    // all, and desk.tsx was keeping it deliberately, reasoning "a row IS
    // coming". For a mistyped command no row is ever coming.
    //
    // The third route is the turn ENDING. `busy: false` on a fetch issued
    // after the send is the server saying no turn is running — so whatever
    // that command was going to write, it has already not written. Note this
    // marks rather than drops: a ghost that vanishes is worse than one that
    // hangs, because the user cannot tell whether it went.
    //
    // Deliberately NOT a validator against a list of known commands: the
    // vocabulary belongs to the CLI and to the user's own skills, both of
    // which change without us, so a list here would rot into a guard that
    // silently stops catching things.
    // this payload says no turn is running. Ordering against the send is
    // carried by CMD_GRACE, which is longer than any round trip — so this
    // needs no `startedAt` comparison of its own.
    const idleNow = !c.busy
    const cmdDead = (g: PendingGhost): boolean =>
      !!g.cmd && !g.failed && idleNow && Date.now() - g.at >= CMD_GRACE
    const mailIds = serverMailIds(c)
    const opIds = serverOpIds(c)
    const pending = e.s.pending
      .map((g) => (cmdDead(g) ? { ...g, failed: true } : g))
      // THE SUBMISSION'S OWN NAME DECIDES FIRST (see PendingGhost.op): a
      // payload showing this ghost's op is showing the durable copy of this
      // very send, so the ghost retires — before the POST has answered, and
      // even off a `failed` mark, which op-evidence proves false (the POST's
      // transport died AFTER the server stored the mail; keeping a "failed"
      // bubble beside the delivered message is the duplicate, wearing a
      // warning).
      .filter((g) => !(g.op && opIds.has(g.op))
        // a FAILED ghost is otherwise no longer waiting for evidence — it
        // survives every filter below and leaves only when the user
        // dismisses it
        && (g.failed
          || (g.mailId ? !mailIds.has(g.mailId)
            : !legacyGhostVisible(c, g))))
      // a ghost made before the first payload has no seq baseline (see
      // addPending). This survivor's message is NOT in this payload — its
      // eventual row must come after everything the payload shows — so the
      // payload's newest seq is a sound baseline, and proof paging becomes
      // reachable for it from here on.
      .map((g) => g.seq0 === UNKNOWN_SEQ
        ? { ...g, seq0: c.messages.length ? (c.messages[c.messages.length - 1]?.seq ?? -1) : -1 }
        : g)
    // superseded scaffolding retires HERE, with its replacement in hand — one
    // atomic patch, so the draft never blinks out ahead of the durable row
    const retire: Partial<Convo> = {}
    const fresh = startedAt >= e.staleAt      // this fetch can SEE the new row
    // THE PAYLOAD IS EVIDENCE TOO. Until now the scaffolding retired only on a
    // websocket event, so losing the one frame that ends a turn left the grey
    // streamed text and the thinking clock on screen FOREVER — beside the
    // durable row that replaced them (the reply rendered twice) and across
    // every later turn (`thinking… for 3100s`). That is a violation of the one
    // rule this app is built on: nothing on screen may depend on having caught
    // an event. `busy:false` is the server saying no turn is running, so
    // nothing can be streaming, and the payload carrying that statement also
    // carries the durable rows — the same atomic handover D-50 requires.
    //
    // ⚠ Only if this request went out AFTER the newest token, though. One
    // issued before the stream began describes a world in which nothing was
    // being typed, and honouring it would blank a draft that is still growing
    // — the same mistake this rule exists to fix, in a new place.
    //
    // Residual, stated rather than hidden: a `text` frame lost MID-turn still
    // leaves that draft up until the turn ends, because no server fact
    // distinguishes "this draft was superseded" from "this draft is still
    // being typed" without going back to the string matching P2 deleted.
    const idle = !c.busy && !streamAdvanced
    // THE EPOCH: the server says a turn's streamed text became durable since
    // this draft began, so the draft is superseded — whether or not the frame
    // that would have said so ever arrived. This is what makes the retirement
    // survive a dropped websocket frame, which the `staleDraft` path cannot.
    //
    // DIFFERS, not "is greater". The token is opaque and the client does no
    // ordering on it, so it cannot reach a wrong conclusion from a value that
    // moved unexpectedly — and a backend restart (which resets the count but
    // changes the boot half) retires the draft rather than stranding it. That
    // is also the safe direction: retiring shows the durable transcript row,
    // while sticking shows the reply twice.
    // "<boot>:<n>" — see supervisor.draft_epoch
    const cut = (c.draft_epoch ?? '').lastIndexOf(':')
    const boot = cut < 0 ? null : c.draft_epoch!.slice(0, cut)
    const made = cut < 0 ? null : Number(c.draft_epoch!.slice(cut + 1))
    const sameBoot = boot !== null && boot === e.epochBoot
    const missed = sameBoot && made !== null && Number.isFinite(made)
      && made > e.textSeen && !!e.s.draft
    if ((fresh && e.staleDraft) || idle || missed) {
      retire.draft = ''; retire.draftOrder = undefined; retire.draftEventId = undefined; retire.draftReplyQuote = undefined
      e.staleDraft = false
    }
    // Re-sync when there is nothing on screen to protect, or when the count
    // belongs to a different server process than the one we were counting
    // against. Deliberately AFTER the decision above.
    if (boot !== null && made !== null && Number.isFinite(made)
        && (!sameBoot || retire.draft !== undefined || !e.s.draft)) {
      // Residual, stated rather than hidden: a message that goes durable in
      // the gap between the last poll and a draft starting is not accounted
      // for here, so a dropped frame in that same window leaves the epoch
      // looking moved once. It retires the new draft a beat early; the next
      // delta redraws it. That is a flicker, not a gap, and it needs BOTH a
      // dropped frame and that exact window.
      e.epochBoot = boot
      e.textSeen = made
    }
    if ((fresh && e.staleThink) || idle) {
      retire.thinking = ''; retire.thinkingOrder = undefined; retire.thinkingEventId = undefined; retire.thinkingReplyQuote = undefined
      retire.thinkSecs = null
      e.staleThink = false
    }
    if (idle && e.thinkT0) { e.thinkT0 = 0; stopClock(e) }
    // Opening a desk mid-stream starts with the server's snapshot. Seed the
    // accumulator before the next delta arrives, without replacing a newer
    // websocket revision or resurrecting scaffolding retired above.
    if (c.busy && !streamAdvanced) {
      for (const row of c.transient ?? []) {
        if (['draft', 'delta'].includes(row.kind) && !e.s.draft && retire.draft === undefined) {
          retire.draftOrder = row.stream_order
          retire.draft = row.text
          retire.draftEventId = row.event_id
          retire.draftReplyQuote = row.reply_quote
        }
        if (['thinking', 'thinking_start', 'thought'].includes(row.kind)
            && !e.s.thinking && retire.thinking === undefined) {
          retire.thinkingOrder = row.stream_order
          retire.thinking = row.text
          retire.thinkingEventId = row.event_id
          retire.thinkingReplyQuote = row.reply_quote
        }
      }
    }
    // normalize, don't cast: LiveRowPayload.text is optional on the wire,
    // LiveRow.text is not — a cast would silently re-open the type hole the
    // typing wave closed
    const live: LiveRow[] = (c.live ?? []).map((r) => ({ ...r, text: r.text ?? '' }))
    // A focus refresh carrying only a delta cannot answer a history request,
    // even if its requested window happens to be large enough.
    const grew = !after && !c.incremental && takeGrowth()
    if (!grew && e.growingOlder !== undefined) e.refreshAgain = true
    const stalledGrowth = grew && !changedConversation && !!c.has_older && !!e.s.chat
      && !olderPageProgress(e.s.chat, c)
    if (stalledGrowth) {
      stalledPage(slug, nid, 'viewport window returned no older rows')
      // A larger window can bring a new live row without bringing history.
      // Keep that usable tail (pending reconciliation already refers to it).
      // An empty malformed page must not erase the last usable transcript.
      if (!c.messages.length) c = { ...c, messages: e.s.chat!.messages }
    }
    if (c.incremental && !e.s.paged && c.messages.length > e.s.win) {
      const messages = c.messages.slice(-e.s.win)
      // Rust before-cursors are the oldest row's decimal seq. A delta's
      // before:null describes the delta, not the retained history window.
      const oldest = messages[0]?.seq
      const before = /^a\d+$/.test(c.conversation_id ?? '') && typeof oldest === 'number'
        ? String(oldest) : tailBefore
      c = { ...c, messages, before, has_older: true }
    }
    if (changedConversation || e.historyRetry?.kind === 'initial' || e.historyRetry?.kind === 'refresh'
      || (grew && !stalledGrowth)) cancelHistoryRetry(e)
    if (stalledGrowth) retryHistory(e, slug, nid, { kind: 'growth', win: askedWin })
    const toolTokens = !c.busy ? {} : changedConversation ? readToolTokens(c.tool_tokens)
      : startedAt >= (e.tokenAt ?? 0) && Array.isArray(c.tool_tokens) ? readToolTokens(c.tool_tokens) : e.s.toolTokens
    const shellOutput = startedAt < (e.outputAt ?? 0) && !changedConversation ? e.s.shellOutput
      : !c.busy ? null : acceptShellOutput(changedConversation ? null : e.s.shellOutput,c.shell_output,c.turn_started_at)
    if (!changedConversation && e.s.paged) c = boundTranscript(e, c)
    patchEntry(e, { chat: c, toolTokens, shellOutput, paged: changedConversation ? false : e.s.paged || reading(e), loaded: true, loadingOlder: Boolean(e.pageInFlight || e.growingOlder !== undefined), pending, live, ...retire, ...(grew ? { olderError: stalledGrowth } : {}) }, ownerVersion)
    // the grow-path settle: a leave-history recorded while this (viewport
    // window growth) refresh was the in-flight work runs now, once no page
    // request remains to own it
    if (e.pendingCollapse && !e.pageInFlight && e.growingOlder === undefined) { e.pendingCollapse = false; collapseWindow(slug, nid) }
  }).catch((error: unknown) => {
    if (!stillFreshest() || requestSerial !== e.requestSerial) return
    const grew = takeGrowth()
    if (isRequestCancelled(error)) {
      cancelHistoryRetry(e)
      patchEntry(e, { loadingOlder: Boolean(e.pageInFlight || e.growingOlder !== undefined) }, ownerVersion)
      if (!e.s.loaded) retryHistory(e, slug, nid, { kind: 'initial' }, false)
      if (e.pendingCollapse && !e.pageInFlight) { e.pendingCollapse = false; collapseWindow(slug, nid) }
      return
    }
    if (grew) retryHistory(e, slug, nid, { kind: 'growth', win: askedWin })
    else if (!e.s.loaded) retryHistory(e, slug, nid, { kind: 'initial' })
    else if (fetchedHistory || e.historyRetry?.kind === 'refresh') retryHistory(e, slug, nid, { kind: 'refresh' })
    patchEntry(e, { loadingOlder: Boolean(e.pageInFlight || e.growingOlder !== undefined), ...(grew ? { olderError: true } : {}) }, ownerVersion)
    if (e.pendingCollapse && !e.pageInFlight && e.growingOlder === undefined) { e.pendingCollapse = false; collapseWindow(slug, nid) }
  }).finally(() => {
    if (ownsRequest() && e.requestSerial === requestSerial) e.inflight = false
    e.requests--
    retainConvo(e)
    if (ownsRequest() && !e.inflight && e.refreshAgain) {
      e.refreshAgain = false
      if (e.subs.size) void refreshConvo(slug, nid)
      else e.dirty = true
    }
  })
}

// (the live/durable reconciliation that used to live here is gone — it moved
// into supervisor._sweep_live, which can see BOTH the live rows and the
// transcript. This file no longer decides what to retire; it renders what the
// server retired.)

export function loadOlder(slug: string, nid: string, rows = CHAT_WINDOW, _viewport = false): boolean {
  const k = key(slug, nid)
  const e = entry(k)
  if (e.s.loadingOlder || e.pageInFlight || (e.s.win >= MAX_WINDOW && !e.historyRetry)) return false
  if (e.s.chat?.has_older === false) { cancelHistoryRetry(e); return false }
  const before = e.historyRetry?.kind === 'page' ? e.historyRetry.before : e.s.chat?.before
  // Viewport filling is history paging too. Enlarging the live tail after a
  // burst can return only newer rows and falsely look like stalled history.
  if (before) {
    const version = e.ownerVersion
    const conversation = e.s.chat?.conversation_id
    const pageSerial = ++e.pageSerial
    e.beforeOlder.forEach(prepare => prepare())
    e.pageInFlight = true
    if (e.historyTimer !== undefined) { clearTimeout(e.historyTimer); e.historyTimer = undefined }
    e.requests++
    // Retain the read range as soon as paging starts. A focus delta arriving
    // before the first page must not trim away rows between it and that page.
    patchEntry(e, { paged: true, loadingOlder: true, olderError: false })
    void fetchHistory(e, slug, nid, Math.max(1, Math.ceil(rows)), before).then(page => {
      const currentPage = e.pageSerial === pageSerial
      if (!currentPage) return
      if (M.get(e.ownerKey) !== e || version !== e.ownerVersion || !e.s.chat) {
        // ⚠ A STALE OR CANCELLED RESPONSE STILL HAS TO END THE FLIGHT.
        // This branch used to `return` with `pageInFlight` still true, and
        // every later request begins `if (e.s.loadingOlder || e.pageInFlight)
        // return false` — so once it was reached, paging was dead for the life
        // of the entry and the desk sat on "loading earlier messages…"
        // forever. I could not drive this from outside the store (it needs the
        // entry to be replaced or re-versioned mid-flight), so it is hardening
        // rather than a reproduced defect — but a leak that silently disables
        // the feature is not worth leaving in on the strength of "I could not
        // get there from here".
        // ⚠ AND `loadingOlder` IS HALF OF THAT GATE. Clearing only
        // `pageInFlight` left the other half set, so paging stayed refused and
        // the desk still read "loading earlier messages…" forever — the same
        // wedge, one field along (desk-review, second pass). The pageSerial
        // guard below keeps cleanup tied to the request that owns the latch:
        // a stale callback may clean up its own abandoned flight, but never a
        // newer page started after reset/remount.
        if (!currentPage) return
        e.pageInFlight = false
        e.pendingCollapse = false
        e.pendingKeep = undefined
        patchEntry(e, { loadingOlder: false })
        return
      }
      if (currentPage) e.pageInFlight = false
      if (!e.subs.size || conversation !== e.s.chat.conversation_id) { e.pendingCollapse = false; e.pendingKeep = undefined; patchEntry(e, { loadingOlder: false }, version); return }
      if (e.pendingCollapse) {
        // the reader left history while this page was in flight: DISCARD
        // the page and run the recorded collapse — applying it would
        // restore the history the reader just left (perf-review round 3)
        e.pendingCollapse = false
        patchEntry(e, { loadingOlder: false }, version)
        collapseWindow(slug, nid)
        return
      }
      const current = e.s.chat
      if ((page.order_epoch ?? 0) !== (current.order_epoch ?? 0)) {
        // The transcript was re-ordered under this page (a compaction, a
        // concurrent send) so the page cannot be merged.
        //
        // ⚠ THE LEAVE-HISTORY INTENT IS NOT ACTUALLY REACHABLE HERE, and the
        // note matters more than the code. desk-review and I independently
        // read this branch as leaking `pendingCollapse` — it returns, so a
        // recorded intent would stay set and fire on some later refresh
        // settle, collapsing the window under a reader mid-read. Tracing it
        // says otherwise: `if (e.pendingCollapse)` is checked ABOVE and
        // returns, so by the time control reaches here that flag is always
        // false and there is nothing to leak. A probe confirmed the branch is
        // never entered with an intent pending.
        //
        // The clearing below therefore does nothing today. It is kept because
        // the guarantee is an ORDERING one — move the epoch check above the
        // pendingCollapse check and the leak becomes real and silent — and
        // because a reader of this branch alone cannot see what protects it.
        const wanted = e.pendingCollapse
        const keep = e.pendingKeep
        e.pendingCollapse = false
        e.pendingKeep = undefined
        patchEntry(e, { loadingOlder: false, paged: false }, version)
        if (wanted) collapseWindow(slug, nid, keep ?? CHAT_WINDOW)
        void refreshConvo(slug, nid, { force: true })
        return
      }
      const ids = new Set(current.messages.map(row => row.row_id ?? row.event_id ?? row.seq))
      if (!olderPageProgress(current, page) || (page.has_older && (!page.before || page.before === before))) {
        stalledPage(slug, nid, 'history cursor or page did not advance')
        patchEntry(e, { loadingOlder: false, olderError: true }, version)
        retryHistory(e, slug, nid, { kind: 'page', before, rows })
        return
      }
      const added = page.messages.filter(row => row.assistant_id || !ids.has(row.row_id ?? row.event_id ?? row.seq))
      cancelHistoryRetry(e)
      // what this page brought in is what the reader (or the viewport fill) asked to see: a following
      // desk's later bounds keep at least this many rows (boundTranscript)
      e.filled = Math.min(PAGED_CAP, added.length + current.messages.length)
      patchEntry(e, { paged: true, loadingOlder: false, olderError: false,
        chat: boundTranscript(e, mergeCommitted(e, { ...current, messages: [...added, ...current.messages],
          before: page.before, has_older: page.has_older },
          // an older page is a server answer too: it confirms the commits it holds
          new Map(page.messages.map(row => [row.row_id ?? row.event_id, row]))), true) }, version)
    }).catch((error: unknown) => {
      const currentPage = e.pageSerial === pageSerial
      if (!currentPage) return
      if (currentPage) e.pageInFlight = false
      if (M.get(e.ownerKey) !== e || version !== e.ownerVersion) {
        // the same wedge as the success path's stale branch: `loadingOlder` is
        // the OTHER half of the request guard, and a surviving entry — the one
        // a rename just re-versioned and moved — keeps it stuck true, refusing
        // every later page and sitting on "loading earlier messages…"
        if (!currentPage) return
        e.pendingCollapse = false
        e.pendingKeep = undefined
        patchEntry(e, { loadingOlder: false })
        return
      }
      const wanted = e.pendingCollapse
      // ⚠ READ THE KEEP BEFORE CLEARING IT. Dropping it here made the collapse
      // below fall back to CHAT_WINDOW (8) however tall the desk was — which
      // is precisely the short-window frame this whole item exists to remove,
      // reintroduced through the failure path (desk-review, second pass).
      const keep = e.pendingKeep
      e.pendingCollapse = false
      e.pendingKeep = undefined
      if (isRequestCancelled(error)) {
        cancelHistoryRetry(e)
        patchEntry(e, { loadingOlder: false }, version)
        if (wanted) collapseWindow(slug, nid, keep ?? CHAT_WINDOW)
        return
      }
      // Preserve already-paged rows and their cursor while the same page retries.
      patchEntry(e, { loadingOlder: false, olderError: true }, version)
      if (!wanted) retryHistory(e, slug, nid, { kind: 'page', before, rows })
      if (wanted) collapseWindow(slug, nid, keep ?? CHAT_WINDOW)
    }).finally(() => { e.requests--; retainConvo(e) })
    return true
  }
  // the VIEWPORT path: no request of its own — widen the window and let the
  // forced refresh carry it. Mark it so that refresh's outcome is reported as
  // this page's outcome.
  const grown = Math.min(MAX_WINDOW, e.s.win + Math.max(1, Math.ceil(rows)))
  e.beforeOlder.forEach(prepare => prepare())
  e.growingOlder = grown
  patch(k, { loadingOlder: true, olderError: false, win: grown })
  void refreshConvo(slug, nid, { force: true })
  return true
}

/** Whether this agent's desk conversation has had its first payload. A send from another surface
(the chats panel, an inbox or docket reply: events/reply.ts) paints its optimistic ghost only
then. On a desk that has not loaded, the ghost's baseline is unknown and the first payload would
set it to its newest row, assuming the send comes after everything shown; but the agent may take
the mail, answer and move on before that desk is opened, so the ghost's row is older than the
window, proof paging never looks for it, and it stood under "queued / undelivered" until the
app closed (4.7.0-alpha.4, @ticket:orgtree/desk-transcript-user-mail-that-already-woke-and-w).
The unloaded desk shows the server's own copy on its first payload instead. Never creates an
entry. */
export function convoLoaded(slug: string, nid: string): boolean {
  return M.get(key(slug, nid))?.s.loaded === true
}

export function addPending(slug: string, nid: string, text: string, reply?: ReplyContext | null, attachments?: DraftAttachment[], op?: string, notice?: boolean, replies?: ReplyContext[]): number {
  const k = key(slug, nid)
  const e = entry(k)
  // Baseline: everything already ACCOUNTED FOR is not this send. That is the
  // payload's copies PLUS the ghosts already standing in for earlier sends of
  // the same text — send "continue" twice before a refresh lands and both
  // ghosts used to carry `seen: 0`, so the server showing ONE copy retired
  // BOTH and the second message went off screen. (D-52 fixed the same-text
  // case across turns; this is the same-instant case its baseline missed.)
  const msgs = e.s.chat?.messages ?? []
  const ghostId = ++GHOST_ID
  patch(k, {
    pending: [...e.s.pending, {
      id: ghostId,
      text, reply, replies, attachments,
      // the submission's own pre-send name — see PendingGhost.op. Optional so
      // legacy callers (and their tests) keep the counting rules unchanged.
      ...(op ? { op } : {}),
      ...(notice ? { notice: true } : {}),
      queuedSeen: serverCopies(e.s.chat ? { ...e.s.chat, messages: [] } : null, text)
        + e.s.pending.filter(g => g.text === text).length,
      seen: serverCopies(e.s.chat, text)
        + e.s.pending.filter((g) => g.text === text).length,
      // −1 on a LOADED-and-empty transcript: the message will be row 0, so
      // the window has moved past it once row 0 is no longer in it. Before
      // the first load the length is unknowable — see UNKNOWN_SEQ.
      seq0: !e.s.loaded ? UNKNOWN_SEQ
        : msgs.length ? (msgs[msgs.length - 1]?.seq ?? -1) : -1,
      at: Date.now(),
    }],
  })
  return ghostId
}

/** Bind only a validated typed response. Old servers retain the legacy path. */
export function bindPendingMail(slug: string, nid: string, ghostId: number, response: unknown): void {
  if (!record(response) || typeof response.id !== 'string'
      || decodeEventRow(response, 'operator').kind !== 'known') return
  const k = key(slug, nid), e = entry(k), mailId = response.id
  const visible = serverMailIds(e.s.chat).has(mailId)
  const isNotice = Boolean((response as { notice?: boolean }).notice)
  // the op path may already have retired the ghost off a payload that raced
  // this response — flatMap over a missing id simply binds nothing
  patch(k, { pending: e.s.pending.flatMap(g => g.id !== ghostId ? [g]
    : visible || (g.op && serverOpIds(e.s.chat).has(g.op)) ? [] : [{ ...g, mailId, ...(isNotice ? { notice: true } : { notice: false }) }]) })
}

/** Mark the ghost for THIS send as a command (desk.tsx, on the response).
 *
 *  It cannot be known at `addPending` time — the ghost is painted before the
 *  POST answers, which is the entire point of it — so the shape arrives one
 *  round trip later and lands on the oldest ghost with this text, exactly as
 *  `dropPending` retires the oldest. */
export function markGhostCommand(slug: string, nid: string, text: string): void {
  const k = key(slug, nid)
  const list = entry(k).s.pending
  const i = list.findIndex((g) => g.text === text && !g.cmd)
  if (i < 0) return
  patch(k, { pending: list.map((g, j) => (j === i ? { ...g, cmd: true } : g)) })
}

/** Dismiss ONE ghost the user has given up on (the ✕ on a pending bubble).
 *
 *  This is screen-only and says so in the UI: a ghost has no durable copy to
 *  retract — `retractMail` is for rows the server owns. What it ends is the
 *  bubble, which for a failed command is the only thing left of it. */
export function dismissPending(slug: string, nid: string, id: number): void {
  const k = key(slug, nid)
  patch(k, { pending: dropOne(entry(k).s.pending, (g) => g.id === id) })
}

/** Retire ONE ghost — the oldest with this text.
 *
 *  It used to filter by text, which retires every send of the same words: a
 *  failed second "yes" took the first one's preview down with it. One call,
 *  one send, one ghost. */
export function dropPending(slug: string, nid: string, text: string): void {
  const k = key(slug, nid)
  patch(k, { pending: dropOne(entry(k).s.pending, (g) => g.text === text) })
}

/** the same list minus the first match — or the same array if nothing matched,
 *  so `patch` can tell that nothing changed */
function dropOne(list: PendingGhost[], hit: (g: PendingGhost) => boolean): PendingGhost[] {
  const i = list.findIndex(hit)
  return i < 0 ? list : [...list.slice(0, i), ...list.slice(i + 1)]
}

/** the composer's optimistic "it is working now", corrected by the next fetch.
 *  True when this call is what made the desk busy. */
export function markBusy(slug: string, nid: string): boolean {
  const k = key(slug, nid)
  const c = entry(k).s.chat
  if (c && !c.busy) {
    // Optimistic send starts a NEW turn. Do not carry the previous turn's
    // activity latch, or its start, across the interval before the server's
    // first refresh: until then no call is this turn's.
    patch(k, { chat: { ...c, busy: true, turn_activity: false, turn_started_at: null } })
    return true
  }
  return false
}

/** Take back a `markBusy` whose send never left: no fetch will correct it
 *  while the organization's engine cannot be reached. */
export function unmarkBusy(slug: string, nid: string): void {
  const k = key(slug, nid)
  const c = entry(k).s.chat
  if (c?.busy) patch(k, { chat: { ...c, busy: false } })
}

// ------------------------------------------------------------------ ingest
/** The newest row this client holds for an assistant id: the streamed one or
 *  the fetched one, whichever has the later revision. */
function knownAssistantRow(e: Entry, id: string): ChatMessage | undefined {
  const streamed = e.assistantRows.get(id)
  const fetched = e.s.chat?.messages.find(row => assistantIds(row).includes(id))
  if (!streamed || !fetched) return streamed ?? fetched
  if (!fetched.assistant_pending) return fetched
  return (fetched.assistant_revision ?? 0) > (streamed.assistant_revision ?? 0) ? fetched : streamed
}

const GAP_HOLD = 64

function holdAssistantGap(e: Entry, delta: ChatMessage): void {
  const id = delta.assistant_id!
  const held = [...(e.assistantGaps.get(id) ?? []), delta]
  e.assistantGaps.set(id, held.slice(-GAP_HOLD))
}

/** Chain every held delta that now has its base; drop the ones it passed. */
function drainAssistantGaps(e: Entry, id: string, row: ChatMessage): ChatMessage {
  const held = e.assistantGaps.get(id)
  if (!held) return row
  let latest = row
  for (;;) {
    const next = held.find(d => d.assistant_base_revision === latest.assistant_revision)
    const out = next && applyAssistantDelta(latest, next)
    if (!out || typeof out === 'string') break
    latest = out
  }
  const rest = held.filter(d => (d.assistant_base_revision ?? 0) >= (latest.assistant_revision ?? 0))
  if (rest.length && latest.assistant_pending && latest.assistant_state !== 'complete') {
    e.assistantGaps.set(id, rest)
  } else e.assistantGaps.delete(id)
  return latest
}

/** Called ONCE per websocket frame, at the app level — not per mounted view.
 *
 *  Since P2 this does NOT assemble a conversation. Anything a view must still
 *  see after the moment passes is a server-owned live row, so an event of that
 *  kind just schedules a (debounced) refetch. What stays here is the
 *  sub-second scaffolding that would be stale before any fetch returned: the
 *  token-by-token draft, and the thinking clock. */
export function ingestStream(slug: string, ev: StreamEvent): void {
  const k = key(slug, ev.node)
  const e = entry(k)
  if(ev.shell_output_clear){e.outputAt=Date.now();patch(k,{shellOutput:null})}
  if (ev.kind === 'shell_output') {
    const shellOutput=acceptShellOutput(e.s.shellOutput,ev.shell_output,e.s.chat?.turn_started_at)
    if(shellOutput!==e.s.shellOutput){e.outputAt=Date.now();patch(k,{shellOutput})}
    return
  }
  if (ev.kind === 'tool_tokens') {
    const start = Date.parse(ev.turn_started_at ?? '')
    const current = Date.parse(e.s.chat?.turn_started_at ?? '')
    if (Number.isFinite(start) && Number.isFinite(current) && start < current) return
    const counts = readToolTokens(ev.tool_tokens)
    if (Object.keys(counts).length) {
      e.tokenAt = Date.now()
      patch(k, { toolTokens: { ...e.s.toolTokens, ...counts } })
    }
    return // never retire partials or issue a transcript/tree refresh for counts
  }
  // ⚠ ANYTHING THAT IS NOT LIVE TEXT PUBLISHES THE BUFFER FIRST. The
  // supersession rules below all read and write `e.s` — `staleDraft`, the
  // epoch counters, the snapshot that blanks the draft — and they must see
  // every token that has arrived, in the order it arrived. Flushing here
  // keeps the ordering against durable rows exactly what it was before
  // tokens were buffered at all; only the number of notifications changed.
  if (ev.kind !== 'delta' && ev.kind !== 'thinking') flushLive(e)
  if (Array.isArray(ev.convo_rows) || Array.isArray(ev.tool_writing)) {
    const committed = ev.convo_rows ?? []
    if (Array.isArray(ev.tool_writing)) e.writingVersion = (e.writingVersion ?? 0) + 1
    e.orderedStream = true
    e.streamAt = Date.now()
    e.streamVersion = (e.streamVersion ?? 0) + 1
    // The same wire frame carries the saved replacements AND which partials
    // they consumed. Publish them together, never clear first and wait for HTTP.
    if (committed.length || Array.isArray(ev.tool_writing)
        || (ev.draft_clear && (!!liveField(e, 'draft') || e.s.chat?.transient?.some(r => ['draft', 'delta'].includes(r.kind))))
        || (ev.thinking_clear && (!!liveField(e, 'thinking') || e.s.thinkSecs !== null
          || e.s.chat?.transient?.some(r => ['thinking', 'thinking_start', 'thought'].includes(r.kind))))) {
      flushLive(e)
      for (const row of committed) {
        if (!row.row_id || !Number.isSafeInteger(row.seq) || !Number.isSafeInteger(row.convo_revision)) continue
        const old = e.committedRows.get(row.row_id)
        if (!old || (old.convo_revision ?? 0) <= row.convo_revision!) e.committedRows.set(row.row_id, row)
      }
      const current = e.s.chat ?? { busy: true, queued: 0, responding: true,
        last_error: null, occupancy: null, messages: [], mail_pending: 0, pending_mail: [] }
      let chat = boundTranscript(e, mergeCommitted(e, { ...current, transient: (current.transient ?? []).filter(row =>
        !(ev.draft_clear && ['draft', 'delta'].includes(row.kind))
        && !(ev.thinking_clear && ['thinking', 'thinking_start', 'thought'].includes(row.kind))
        && !(Array.isArray(ev.tool_writing) && row.kind === 'tool_writing')),
        ... (Array.isArray(ev.tool_writing) ? { transient: [
          ...(current.transient ?? []).filter(row => row.kind !== 'tool_writing'
            && !(ev.draft_clear && ['draft', 'delta'].includes(row.kind))
            && !(ev.thinking_clear && ['thinking', 'thinking_start', 'thought'].includes(row.kind))),
          ...ev.tool_writing.filter(row => row.kind === 'tool_writing' && !!row.tool_id && !!row.started_at),
        ] } : {}),
      }))
      // A clear frame can reach the desk one frame BEFORE the committed row that takes the call over (rig-opus trace 2026-11-04: store
      // [call] -> [] with neither row on screen for a render = the transcript dips 28 px and the scrollbar bounces). A writing row that
      // the list no longer carries is therefore KEPT, marked retiring, until a saved row carries its tool id (the desk's dedup hides it
      // from then on) or RETIRE_MS passes (a call that never commits must not linger); socketLost() ends it at once.
      if (Array.isArray(ev.tool_writing)) {
        const now = Date.now(), nextIds = new Set(ev.tool_writing.map(r => r.tool_id))
        const kept = (current.transient ?? []).filter(r => r.kind === 'tool_writing' && !!r.tool_id && !nextIds.has(r.tool_id)
          && !chat.messages.some(m => m.tools?.some(t => t?.id === r.tool_id)))
          .map(r => ({ ...r, retiring_at: r.retiring_at ?? now })).filter(r => now - r.retiring_at! < RETIRE_MS)
        if (kept.length) { chat = { ...chat, transient: [...(chat.transient ?? []), ...kept] }; scheduleRetire(k, e) }
      }
      const cleared: Partial<Convo> = {}
      if (ev.draft_clear) {
        cleared.draft = ''; cleared.draftOrder = undefined; cleared.draftEventId = undefined; cleared.draftReplyQuote = undefined
        e.staleDraft = false
      }
      if (ev.thinking_clear) {
        cleared.thinking = ''; cleared.thinkingOrder = undefined; cleared.thinkingEventId = undefined; cleared.thinkingReplyQuote = undefined
        cleared.thinkSecs = null; e.thinkT0 = 0; stopClock(e); e.staleThink = false
      }
      patch(k, { chat, ...cleared })
    }
  }
  if (isAssistantSnapshot(ev.assistant_row)) {
    let row = ev.assistant_row
    if (e.s.chat?.assistant_scope && e.s.chat.assistant_scope !== row.assistant_scope) {
      nudge(slug, ev.node)
      return
    }
    if (row.assistant_materialized) {
      // The server has already read this occurrence from the transcript,
      // even if this window never saw it or has since paged past it. Keep
      // the current view until the fetch replaces it; never resurrect a
      // retained snapshot from a delayed frame.
      for (const id of assistantIds(row)) e.assistantNative.add(id)
      nudge(slug, ev.node)
      return
    }
    if (assistantIds(row).some(id => e.assistantNative.has(id))) return
    if (isAssistantDelta(row)) {
      // only the text added since assistant_base_revision rides the frame
      // (supervisor.wire_reply_frame); a missing base costs one refetch
      const out = applyAssistantDelta(knownAssistantRow(e, row.assistant_id!), row)
      if (out === 'stale') return
      if (out === 'gap') {
        holdAssistantGap(e, row)
        nudge(slug, ev.node)
        return
      }
      row = out
    }
    row = drainAssistantGaps(e, row.assistant_id!, row)
    const current = e.s.chat ?? { busy: true, queued: 0, responding: true,
      last_error: null, occupancy: null, messages: [], mail_pending: 0, pending_mail: [] }
    const prior = e.assistantRows.get(row.assistant_id!)
    const latest = mergeAssistantRows(prior ? [prior, row] : [row])[0]!
    e.assistantRows.set(row.assistant_id!, latest)
    const chat = boundTranscript(e, mergeCommitted(e, { ...current, assistant_identity: 1,
      assistant_scope: row.assistant_scope }))
    e.streamAt = Date.now()
    e.streamVersion = (e.streamVersion ?? 0) + 1
    patch(k, { chat, draft: '', draftEventId: undefined, draftReplyQuote: undefined })
    if (row.assistant_state === 'complete') {
      e.thinkT0 = 0
      stopClock(e)
      e.staleThink = true
      e.staleAt = Date.now()
      nudge(slug, ev.node)
    }
    return
  }
  const received = ev.committed_row
  if (ev.kind === 'steered' && received?.role === 'user' && received.steered
      && typeof received.row_id === 'string' && typeof received.text === 'string'
      && typeof received.ts === 'string') {
    const current = e.s.chat ?? { busy: true, queued: 0, responding: true,
      last_error: null, occupancy: null, messages: [], mail_pending: 0, pending_mail: [] }
    if (!current.messages.some(row => (row.row_id ?? row.event_id) === received.row_id)) {
      e.committedRows.set(received.row_id, received)
    }
    const chat = boundTranscript(e, mergeCommitted(e, current))
    const mailIds = serverMailIds(chat)
    const opIds = serverOpIds(chat)
    // same order as the fetch path: the submission's own name decides first,
    // and clears a false `failed` too (see PendingGhost.op)
    const pending = e.s.pending.filter(g => !(g.op && opIds.has(g.op))
      && (g.failed || (g.mailId ? !mailIds.has(g.mailId)
        : serverCopies(chat, g.text) <= g.seen)))
    patch(k, { chat, pending })
    nudge(slug, ev.node)
    return
  }
  if (ev.kind === 'thinking_start') {
    // the block OPENED — the only marker that survives sealing, and the only
    // one that is early (a sealed think's deltas can all arrive at the end,
    // which would start the clock as it stops)
    e.thinkT0 = Date.now()
    e.streamAt = e.thinkT0
    e.streamVersion = (e.streamVersion ?? 0) + 1
    startClock(k, e)
    e.staleThink = false
    patch(k, { thinking: '', thinkingOrder: ev.stream_order, thinkSecs: 0, thinkingEventId: ev.event_id, thinkingReplyQuote: ev.reply_quote })
    return
  }
  if (ev.kind === 'thinking') {
    e.streamAt = Date.now()
    e.streamVersion = (e.streamVersion ?? 0) + 1
    if (!e.thinkT0) { e.thinkT0 = Date.now(); startClock(k, e); patch(k, { thinkSecs: 0 }) }
    // a fresh thought must not continue a superseded one
    const base = liveBase(e, 'thinking', e.staleThink)
    const eventId = ev.event_id ?? (e.staleThink ? undefined : liveField(e, 'thinkingEventId'))
    e.staleThink = false
    queueLive(e, { thinkingOrder: ev.stream_order ?? e.s.thinkingOrder, thinking: (base + ev.text).slice(-2000), thinkingEventId: eventId, thinkingReplyQuote: ev.reply_quote })
    return
  }
  if (ev.kind === 'delta') {
    e.streamAt = Date.now()
    e.streamVersion = (e.streamVersion ?? 0) + 1
    const base = liveBase(e, 'draft', e.staleDraft)
    // a draft that is STARTING (nothing on screen, or what was there has been
    // superseded) records the epoch it began in — everything the server marks
    // durable from here on supersedes it. A draft that is merely GROWING keeps
    // its original baseline, or each new token would move the goalposts and
    // the draft could never be retired by state at all.
    const eventId = ev.event_id ?? (e.staleDraft ? undefined : liveField(e, 'draftEventId'))
    e.staleDraft = false
    queueLive(e, { draftOrder: ev.stream_order ?? e.s.draftOrder, draft: (base + ev.text).slice(-12000), draftEventId: eventId, draftReplyQuote: ev.reply_quote })
    return
  }
  if (Array.isArray(ev.convo_rows)) {
    // New-engine frames say exactly which partials were consumed. The other
    // partial can still be streaming; legacy phase heuristics must not retire
    // it when the completed row's HTTP reconciliation returns.
    if (ev.kind === 'text') e.textSeen += 1
    if (ev.kind !== 'token_counts') nudge(slug, ev.node)
    return
  }
  // A durable row landed (text / tool / sticky output): the thinking phase is
  // over and the draft has been superseded by the real message.
  //
  // SUPERSEDED IS NOT REPLACED. These used to be blanked right here, but the
  // row that replaces them only arrives with the refetch `nudge()` schedules
  // below — 200 ms of debounce plus a round-trip later. In between, the grey
  // live text vanished and nothing stood in its place: the message, tool call
  // or response simply went missing for a moment and then came back (user bug
  // 2026-08-03). So mark them stale and let the FETCH clear them, in the same
  // patch that installs the payload carrying their replacement — atomic, so
  // there is neither a gap nor a frame where both are on screen.
  //
  // The clock stops immediately, because that is a fact about the world rather
  // than something being rendered: it is no longer thinking.
  e.thinkT0 = 0
  stopClock(e)
  e.staleThink = true
  e.staleAt = Date.now()
  if (ev.kind === 'text') { e.staleDraft = true; e.textSeen += 1 }
  // A delivery notification schedules a fetch; it does not render mail.
  // Keep its preview until refresh installs the replacement in one patch.
  nudge(slug, ev.node)
}

/** Coalesce a burst of events into ONE refetch. A turn emits several rows in
 *  quick succession and every one of them wants the same payload. */
function nudge(slug: string, nid: string): void {
  const e = entry(key(slug, nid))
  // The poll is mount-gated; the event path must be too, or a busy org pays
  // one read_chat per node per event burst with nobody looking. Deferred, not
  // dropped: the next subscribe settles it immediately (see useConvo).
  if (!e.subs.size) { e.dirty = true; return }
  if (e.nudge) return
  e.nudge = setTimeout(() => {
    e.nudge = null
    void refreshConvo(slug, nid, { force: true })
  }, NUDGE_MS)
}

export function ingestPulse(slug: string, ev: PulseEvent): void {
  const k = key(slug, ev.node)
  const e = entry(k)
  // same rule as ingestStream: a pulse decides what is stale, so it must see
  // every token that arrived before it
  flushLive(e)
  if (ev.event === 'turn_done') {
    e.outputAt=Date.now()
    patch(k, { toolTokens: {}, shellOutput: null })
    // the live tail is cleared server-side (sticky rows survive there); here
    // only the sub-second scaffolding needs resetting — and by the same rule as
    // ingestStream, it retires on the FETCH below rather than right now, or the
    // final message blinks out between the turn ending and the payload landing
    e.thinkT0 = 0
    stopClock(e)
    e.staleDraft = true
    e.staleThink = true
    e.staleAt = Date.now()
  }
  // same mount gate as nudge(): defer, don't fetch blind
  if (!e.subs.size) { e.dirty = true; return }
  void refreshConvo(slug, ev.node, { force: true })
}

// ------------------------------------------------------------------- timers
function startClock(k: string, e: Entry): void {
  if (e.clock) return
  // no subscribers, no ticking — an unwatched node whose end-of-turn frame is
  // lost would otherwise patch thinkSecs at 1 Hz forever. thinkT0 keeps the
  // truth; the next subscribe resumes the clock (see useConvo).
  if (!e.subs.size) return
  e.clock = setInterval(() => {
    if (!e.thinkT0) return stopClock(e)
    // The seconds are only DRAWN by the empty "thinking… for Ns" placeholder. Once thought text streams
    // in, nothing shows them, so the clock parks (thinking_start restarts it) instead of re-rendering
    // every desk subscriber each second for an unchanged screen.
    if (e.s.thinking) return stopClock(e)
    // (patch() already ignores a tick whose value equals the current one)
    patch(k, { thinkSecs: Math.round((Date.now() - e.thinkT0) / 1000) })
  }, 1000)
}

function stopClock(e: Entry): void {
  if (e.clock) { clearInterval(e.clock); e.clock = null }
}

/** THE HEARTBEAT. If anything is watching this node, refetch it — full stop.
 *
 *  This used to be `pollWhileBusy(..., !!chat?.busy)`, and that was a
 *  bootstrap trap: the refresh loop was gated on a field that ARRIVES IN THE
 *  PAYLOAD THE LOOP FETCHES. Open a desk whose last payload said `busy:false`
 *  while the node was in fact working — a turn that began during a websocket
 *  gap, an event that never arrived, a view mounted at the wrong moment — and
 *  the poll never starts, so nothing can ever correct the belief that made it
 *  not start. The view then sits frozen until it is unmounted (zoom out) or
 *  the page is reloaded, which is exactly what the user reported, twice.
 *
 *  Liveness must never depend on state that could itself be stale. "Is anyone
 *  looking at this node" is known LOCALLY and cannot be wrong, so that is the
 *  gate. Cadence still adapts — fast while the payload says busy, slow
 *  otherwise — but the difference is only how often, never whether. */
function beat(k: string, slug: string, nid: string): void {
  const e = entry(k)
  if (e.eventDriven || e.poll || !e.subs.size) return
  const tick = () => {
    const cur = entry(k)
    if (cur.eventDriven || !cur.subs.size) { cur.poll = null; return }
    void refreshConvo(slug, nid)
    cur.poll = setTimeout(tick, cur.s.chat?.busy ? BUSY_POLL_MS : IDLE_POLL_MS)
  }
  e.poll = setTimeout(tick, BUSY_POLL_MS)
}

/** Drop the CONTENT for every node — used when the viewer switches orgs, so a
 *  stale conversation can never be shown under a different tree.
 *
 *  ⚠ It resets entries IN PLACE and deliberately does not `M.clear()`. A
 *  mounted view has already handed its re-render callback to a specific Entry
 *  object; discarding the map would leave that callback attached to an
 *  orphan, and every later patch would notify a set nobody is listening to —
 *  a permanently deaf view that looks exactly like the staleness this whole
 *  file exists to prevent. Identity of the Entry is load-bearing. */
/** The org's websocket closed or is reconnecting: a clear frame for a finished call may have been missed, so the websocket stops being
 *  the authority for tool_writing rows until it delivers a writing list again (see the merge in refreshConvo). The next snapshot then
 *  decides, and a row that is gone on the engine is gone here too. */
export function socketLost(slug: string): void {
  for (const [k, e] of M) if (k.startsWith(slug + '/')) { e.writingVersion = 0; expireRetiring(k, true) }
}

/** How long a writing row whose clear frame arrived stays until a saved row claims it (see ingestStream). */
export const RETIRE_MS = 2000
function expireRetiring(k: string, all = false): void {
  const e = M.get(k)
  if (!e) return
  if (e.retireTimer !== undefined) { clearTimeout(e.retireTimer); e.retireTimer = undefined }
  const chat = e.s.chat
  if (!chat?.transient?.some(r => r.retiring_at !== undefined)) return
  const now = Date.now()
  const transient = chat.transient.filter(r => r.retiring_at === undefined || (!all && now - r.retiring_at < RETIRE_MS))
  if (transient.length !== chat.transient.length) patchEntry(e, { chat: { ...chat, transient } })
  if (transient.some(r => r.retiring_at !== undefined)) scheduleRetire(k, e)
}
function scheduleRetire(k: string, e: Entry): void {
  if (e.retireTimer !== undefined) clearTimeout(e.retireTimer)
  e.retireTimer = setTimeout(() => { e.retireTimer = undefined; expireRetiring(k) }, RETIRE_MS + 50)
}

export function resetConvos(): void {
  M.forEach((e) => {
    if (e.retireTimer !== undefined) { clearTimeout(e.retireTimer); e.retireTimer = undefined }
    cancelHistoryRetry(e)
    stopClock(e)
    // ⚠ Only unwatched entries lose their poll. React runs child effects
    // before parent effects, so on an org switch the new desks have ALREADY
    // subscribed (and beat() armed their polls) by the time App's reset effect
    // runs — clearing those polls left every surviving view heartbeat-less,
    // which is verbatim the frozen-desk failure beat() exists to abolish.
    // Entries with subscribers ARE the new org's; their poll stands.
    if (e.poll && !e.subs.size) { clearTimeout(e.poll); e.poll = null }
    if (e.nudge) { clearTimeout(e.nudge); e.nudge = null }
    // the conversation being discarded owns these tokens; they must not land
    // in whatever this entry is reused for
    cancelLive(e)
    e.thinkT0 = 0
    e.staleDraft = false
    e.staleThink = false
    e.textSeen = 0
    e.epochBoot = null
    e.staleAt = 0
    e.streamAt = 0
    e.streamVersion = 0
    e.inflight = false
    e.inflightAt = 0
    e.fetchedAt = 0
    e.installed = 0
    // Invalidate every callback that belongs to the conversation being
    // discarded.  A reset is used for org switches and reconnect/remount
    // recovery; a page response from the old snapshot must not install into
    // the new one or leave its history-flight latch set forever.
    e.ownerVersion++
    e.requestSerial++
    e.pageSerial++
    e.pageInFlight = false
    e.pendingCollapse = false
    e.pendingKeep = undefined
    e.filled = undefined
    e.dirty = false
    e.assistantRows.clear()
    e.assistantGaps.clear()
    e.assistantNative.clear()
    e.committedRows.clear()
    e.s = BLANK
    e.subs.forEach((cb) => cb())
    retainConvo(e)
  })
}

/** A rejected/unknown send keeps its exact quote and attachments for explicit recovery. */
export function failPending(slug: string, nid: string, id: number, error: string): void {
  const k = key(slug, nid), e = entry(k)
  patch(k, { pending: e.s.pending.map(g => g.id === id ? { ...g, failed: true, error } : g) })
}
