// dm/DmPanel.tsx — THE USER'S MAILBOX AS CHATS (4.7.0).
//
// USER 2026-11-22 m200806e4af28: "a revamp of the user mailbox panel. structure
// it to look and work like hubchat. this is a fully frontend based change, it
// should function the same way under the hood. every open "dm" represents a
// user audience or agent with a direct user line, closing a dm rescinds the
// audience."
//
// So this panel is a second view of exactly what the classic mailbox
// (`InboxPanel`, App.tsx) reads and does: the same inbox record and history
// pages, the same audiences, the same request cards, the same send, reply,
// read, delete and acknowledge calls. What it changes is the shape: one chat
// per counterparty (dm/model.ts decides which), its mail as bubbles oldest to
// newest, and one message box under them.
//
// It reuses the app's own pieces rather than variants of them (UX symmetry):
// the two-pane frame that collapses its list when narrow (`CollapsibleMailer`,
// as mail and presentations), the mail body and its files (`MailMessageBody`,
// `MailAttachments`), the request card (`InboxAskCard`), the composer every
// contextual reply uses (`MailReplyBox`), the agent's name and model chip, its
// status line, and for New chat the agents list itself (`AgentTray`).
//
// Rulings built here (USER 2026-11-22 m1454e651500e, m321dab754e52):
//   1. a top-level agent's chat cannot be closed; only an audience grant can,
//      and the close control's tooltip says which case this is;
//   2. closing asks for no confirmation;
//   3. New chat opens a copy of the agents list with all its features;
//   4. requests work as they do everywhere, one bubble per tab;
//   5. a notice has a dashed border, a request a small label, files are chips;
//      the border is the chat background's colour, thick and widely spaced,
//      and a notice wears no label (USER 2026-11-23 mae2b1aa37a9b, m7012356beca4);
//   6. newest chat first, an unread count on each;
//   8. one panel per org, with that org's agents only.
//
// Prototype feedback (USER 2026-11-23 mae2b1aa37a9b): an audience request is a
// chat of its own, first in the list and marked, approved or denied in the
// chat, and approved by writing to it; the message box has the agent's fast
// mode and effort; the chat's header has the agent's link and its settings.
//
// A project's chat is one thread (USER 2026-11-23 mb52269db6058; dm/model.ts
// folds it): the user's message says who holds it, a member's answer is
// there under the agent's name, Reply on a member's bubble writes to that
// member, Reply on the user's own message is a follow-up to its holder, and
// a megaphone send is recorded once.

import { Fragment, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import type { DragEvent as ReactDragEvent, KeyboardEvent as ReactKeyboardEvent, MouseEvent as ReactMouseEvent, ReactNode } from 'react'
import type { AskInfo, InboxPayload, MailEntry, ToastFn, TreePayload } from '../types'
import {
  audienceAction, broadcastMessage, checkForward, clearInbox, deleteUserMail, fileBase, fileUrl, forwardMessages, getAudiences,
  getMailById, markRead, retractMail, runOp,
} from '../api'
import type { MailTransfer, RetractResult } from '../api'
import { useMessageTransfers } from '../canvas/transfers'
import { plainMd } from '../canvas/markdownmath'
import { useRecordInbox } from '../recordpanelhooks'
import { useMailboxHistory } from '../usemailhistory'
import { markReadNow, readLocally, settleReadsFromBox, useLocalReads } from '../mailread'
import { mailInboxRead } from '../canvas/mailrefs'
import { askIsOpen, openAsks, submittedCards } from '../canvas/openasks'
import { answeredAsk, unsendSubmittedAsk, useSubmittedAsks } from '../asksubmitted'
import { InboxAskCard, scopeItemLabel } from '../canvas/asks'
import { PinFrame } from '../canvas/modalpin'
import { CollapsibleMailer } from '../canvas/narrowlist'
import {
  DELETE_USER_MAIL_CONFIRM, MailAttachments, MailMessageBody, MailReplyBox,
} from '../canvas/mail'
import type { RestoreComposerPayload } from '../canvas/mail'
import type { ComposerObject } from '../canvas/composerobjects'
import { attachmentOnlyBody, filesLine } from '../canvas/attachonly'
import { readSketchHead, sketchAction, type SketchOpener } from '../canvas/sketch'
import { NodeLink, TierChip, nodeTierOf } from '../canvas/identity'
import { agentTooltipProps, ChatsWindowLinks, useAgentNavRegistry } from '../canvas/agentnav'
import { nodeMenuAction } from '../canvas/objectactions'
import { ConfirmModal } from '../canvas/modals'
import { ActiveAgentsFilter, AgentTray, trayRows } from '../canvas/agenttray'
import { AgentEffortButton, TrayStatus } from '../canvas/desk'
import { FastModeButton } from '../canvas/fastmodebutton'
import { UrgentAgentOptions } from '../canvas/dnd'
import { projectBroadcastRecipients } from '../canvas/projectdesk'
import { InboxNoListeners, inboxListened } from '../canvas/inboxwarning'
import { listenersLive } from '../canvas/listeners'
import { useDndRecipients } from '../nodemetadata'
import type { UrgentAgentMail } from '../canvas/dnd'
import type { LocateMail } from '../canvas/mailreply'
import { resolveRef } from '../canvas/reflinks'
import { readComposerDraft, readDraftList, readDraftUrgent, writeComposerDraft, writeDraftList, writeDraftUrgent } from '../composerdrafts'
import { openSettingsAt } from '../canvas/settingskit'
import { ListAge } from '../canvas/listage'
import { SenderChip } from '../canvas/senderchip'
import { HubContactChip, isHubAddress, requestTranscriptMail } from '../canvas/agentmentions'
import { isCurrentOrgAddress } from '../canvas/netmentions'
import { agentCopyEntry, contextMenuBelongsTo, copyToClipboard, useContextMenu, useContextMenuOpen } from '../canvas/contextmenu'
import { isMenuItem } from '../canvas/contextmenu'
import type { MenuEntry, MenuItem } from '../canvas/contextmenu'
import { mailMenuEntries } from '../canvas/mailidentity'
import { mailRowCopyText } from '../canvas/copytext'
import { FORWARD_MAX_MESSAGES, forwardBrief, forwardTargetOf, mailForward } from '../canvas/forwardmail'
import type { ForwardTarget } from '../canvas/forwardmail'
import { useComposerEnter } from '../enterkey'
import { composerSendKey } from '../composerkeys'
import type { CopyableMailRow } from '../canvas/copytext'
import { refToken } from '../canvas/reflinks'
import type { RefRoutes } from '../canvas/reflinks'
import { JobAckPane, needsAck } from '../canvas/jobackpane'
import { acknowledgeJob } from '../canvas/jobacks'
import {
  audienceGrantTooltip, isMailNotice, jumpKey, USER, useEsc, usePolled,
} from '../canvas/shared'
import type { CanvasNode, MailRow } from '../canvas/shared'
import { decodeEventRow } from '../events/decode'
import { projectEvent } from '../events/project'
import { noticeSummary } from '../events/change'
import { sendLinkedReply, sendPanelMessage } from '../events/reply'
import type { ReplyTarget } from '../generated/events'
import type { SelectionDraft, SelectionTarget } from '../replySelection'
import {
  AddReactionIcon, ArrowDownIcon, CampaignIcon, ChatBubbleIcon, CheckIcon, ChipIcon, CloseIcon, CopyIcon, ForwardIcon, HearingIcon, NewChatIcon,
  NotificationsIcon, NotificationsOffIcon, ReplyIcon, ScheduleIcon, SettingsIcon, UndoIcon, WarnIcon,
} from '../icons'
import { EmojiPicker, ReactionBar, ReactionPicker, canUserReactToMail, quickReactionStrip, useMailReactions, type AnchorRect } from '../canvas/reactions'
import type { MailReaction } from '../types'
import { fmtDay, fmtFull, fmtHm, fmtStamp, isToday } from '../timefmt'
import { useSurfaceDocument } from '../popout'
import { askForMailbox, CHATS_TITLE, setShownChat } from '../mailboxpref'
import { useSurfaceFeed } from '../lib/surfacefeed'
import { mailboxViewEntries, VIEW_WORDS } from '../canvas/mailboxviews'
import { dmAudienceLoss, dmChats, dmClose, dmNodes, dmReceipt, dmWaiting, dmWriting } from './model'
import type { DmChat, DmEntry, DmNode } from './model'
import {
  UNSEND_LABEL, canUnsendEntry, extractUnsentComposerState, findUnsendableAskAnswer,
  hasOpenMenuOrDialog, isSilentAlreadyReadRefusal, unsendRefusalOutcomeForEntry, unsendRefusalText, unsendToast,
} from './unsend'
import { isMacPlatform } from '../shortcuts'
import { registerLocalUndo } from '../undokeys'
import type { RestoredComposerState } from './unsend'
import './dm.css'

const PROFILE = 'operator' as const
/** Bubbles from one side closer together than this read as one group. */
const GROUP_GAP_MS = 5 * 60000
/** How many resolved requests stay in the history: the classic mailbox's own
 *  number (App.tsx `askDone`, ledger ASK_HISTORY_KEEP). */
const ASK_HISTORY_KEEP = 8
/** A CHAT DRAWS A WINDOW OF ITS HISTORY (USER 2026-11-24 m46fce69c48c9: "needs
 *  to load a maximum of X messages and dynamically load more as i scroll up").
 *  Hubchat's numbers (its lib/store.ts PAGE, Conversation.tsx TRIM_AT and
 *  TRIM_KEEP): the newest 50 when it opens, 50 more each time the top comes
 *  near, and back at the newest message with more than 300 drawn it keeps 100. */
export const DM_PAGE = 50
export const DM_TRIM_AT = 300
export const DM_TRIM_KEEP = 100
/** the feed's hold while a context menu is open (lib/followbottom.ts `hold`), and none */
const MENU_HOLD: readonly string[] = ['menu'], NO_HOLD: readonly string[] = []
/** the "new messages" line as a row of the feed: where a chat with unread mail opens */
const NEW_MARK = '\u0000new'
/** how near the top (px) the next older page is asked for (Hubchat's 400) */
const NEAR_TOP = 400
/** The mailbox's history is one list for every chat, so a page may hold
 *  nothing of this one. Without the reader's hand on it, a chat asks for at
 *  most this many such pages in a row at full speed. */
const IDLE_PAGES = 3
/** ...and after them, a view that does not scroll (so cannot be scrolled to
 *  ask) reads on by itself, one page per this many ms, until it fills or the
 *  history ends. A full view waits for the reader. (`dmTiming` so a test need
 *  not wait a second per page.) */
export const dmTiming = { slowPageMs: 1000 }
/** the most pages a jump to a quoted message reads before it gives up */
const SEEK_PAGES = 40
/** the key a chat's unsent text, files and reply targets are kept under */
export const dmDraftKey = (slug: string, peer: string) => `dm:${slug}/${peer}`

export interface DmPanelProps {
  slug: string
  tree: TreePayload
  toast: ToastFn
  refresh?: () => void
  close: () => void
  /** a mail (or `ask:<id>`) to open its chat on, as the classic mailbox selects it */
  jumpTo: string | null
  /** the request's own identity, so a repeat click is a new request */
  jumpSeq?: number | null
  /** the chat holding `jumpTo`, where the asker knew it: the user's own mail read back by id names no recipient
   *  (View in chat, mailboxpref viewMailIn) */
  jumpPeer?: string
  /** open the chat with this agent; a new `seq` is a new request */
  openChat?: { peer: string; seq: number; grant?: boolean; reply?: ComposerObject } | null
  /** called once `openChat` has been consumed so reopening the panel cannot replay it */
  onOpenChatHandled?: (seq: number) => void
  /** back from the classic mailbox (its toggle): reopen the chat that was open, or none, and choose nothing afresh */
  resume?: boolean
  onFocusAgent?: (agentId: string) => void
  /** the chat header's gear; without it the panel asks for the settings
   *  window itself (`openSettingsAt`, which the canvas answers) */
  onAgentSettings?: (agentId: string) => void
  /** "View in classic inbox" (USER 2026-11-25 ma79665bf7f2e): switch to the classic mailbox on this mail,
   *  through its own reference jump (folder, filter, lookup, not-found notice). Absent: no entry. */
  onViewClassic?: (mailId: string) => void
  /** the panel's reference routes, exactly as the classic mailbox's bodies use them */
  refs: RefRoutes
  /** the title bar's actions: the switch back to the classic mailbox */
  headerActions?: ReactNode
}

/** The name a chat is listed and headed under. */
export const dmName = (chat: Pick<DmChat, 'kind' | 'peer'>): string =>
  chat.kind === 'system' ? 'System' : chat.peer

/** STREAM PRIVACY: an outside sender's name is hidden wherever the chats write it, as its chip is
 *  (`HubContactChip`); an agent's or a project's name never is. Spread onto the element holding the name. */
export const dmNameField = (peer: string): { 'data-streamer-field'?: 'external' } =>
  isHubAddress(peer) && !isCurrentOrgAddress(peer) ? { 'data-streamer-field': 'external' } : {}

/** A list row reads as plain words: the body's Markdown, LaTeX and rich formatting are dropped by the
 *  same lexer that renders them (plainMd; a callout reads "Title: words"). */
const brief = (text: string | null | undefined) => plainMd(text).slice(0, 120)

/** One line that says what a mail is about: its typed event's summary, else
 *  its text, else its files (the classic list row's own rule). */
function mailBrief(m: MailRow): string {
  // a forward says its note or what it forwards (forwardmail.ts), never the frame its agent reads
  const forwarded = forwardBrief(m)
  if (forwarded !== null) return brief(forwarded)
  const decoded = decodeEventRow(m, PROFILE)
  const text = brief(decoded.kind === 'known' ? noticeSummary(decoded.event, m.from) : m.body)
  // the old placeholder of a files-only message is no text: its files say what it is (attachonly.ts)
  if (text && !attachmentOnlyBody(m.body, m.attachments)) return text
  return filesLine(m.attachments ?? [])
}

/** What a request says in a list row. */
const askBrief = (a: AskInfo): string => {
  const first = a.tabs?.[0]
  return brief(first?.question || first?.label || a.question
    || (a.items?.length ? a.items.map(scopeItemLabel).join(' · ') : '')
    || (a.old != null ? `credits ${a.old} → ${a.new}` : 'a request'))
}

/** the calendar day an instant falls on, in the display zone */
const dayKey = (at: string) => fmtStamp(at).slice(0, 10)
const dayLabel = (at: string) => {
  if (isToday(at)) return 'Today'
  const year = fmtStamp(at).slice(0, 4), now = fmtStamp(new Date().toISOString()).slice(0, 4)
  return year && year !== now ? `${fmtDay(at)} ${year}` : fmtDay(at)
}

/** The mail kinds a bubble names with a small label (USER m1454e651500e,
 *  ruling 5: requests get a small label). An ordinary message has none. */
const KIND_LABEL: Readonly<Record<string, string>> = { question: 'Question', decision: 'Decision' }
/** the user's reply on a presentation or a ticket: the bubble under its quote, with this tag (USER 2026-11-27
 *  macaf4dfd8733 "presentation replies still get this unusual card in the chat", m49bccaba0b87 "same here") */
const REPLY_LABEL: Readonly<Record<string, string>> = { 'reply.document': 'Presentation reply', 'reply.docket': 'Ticket reply' }

/** Re-render when the window this panel is in gains or loses the user. */
function useWindowActive(): boolean {
  const owner = useSurfaceDocument()
  const read = useCallback(() => owner.visibilityState !== 'hidden' && owner.hasFocus(), [owner])
  const [active, setActive] = useState(read)
  useEffect(() => {
    const win = owner.defaultView
    const update = () => setActive(read())
    update()
    win?.addEventListener('focus', update); win?.addEventListener('blur', update)
    owner.addEventListener('visibilitychange', update)
    return () => {
      win?.removeEventListener('focus', update); win?.removeEventListener('blur', update)
      owner.removeEventListener('visibilitychange', update)
    }
  }, [owner, read])
  return active
}

// THE OPEN CHAT IS REMEMBERED PER ORG ON THIS COMPUTER (USER 2026-11-26 m96984bdf995c "closing and reopening the
// chats panel still loses the active chat i had selected"; @coordinator-opus ruling): kept with the panel's other
// remembered UI state, in localStorage like the Chats/classic choice (mailboxpref.ts), so a popped-out window and
// the app after a restart reopen it too. A write storage refuses still holds for this window.
const rememberKey = (slug: string) => `orgtree-dm-open:${slug}`
const heldOpen = new Map<string, string | null>()
const remembered = (slug: string): string | null => {
  try { return window.localStorage.getItem(rememberKey(slug)) } catch { /* storage refused: this window's own choice */ }
  return heldOpen.get(slug) ?? null
}
const remember = (slug: string, peer: string | null): void => {
  heldOpen.set(slug, peer)
  try {
    if (peer) window.localStorage.setItem(rememberKey(slug), peer)
    else window.localStorage.removeItem(rememberKey(slug))
  } catch { /* kept in heldOpen */ }
}

export function DmPanel({ slug, tree, toast, refresh, close, jumpTo, jumpSeq, jumpPeer, openChat, onOpenChatHandled, resume,
  onFocusAgent, onAgentSettings, onViewClassic, refs, headerActions }: DmPanelProps) {
  const nodes = useMemo(() => dmNodes(tree), [tree])
  // ⚠ THE SAME READS THE CLASSIC MAILBOX MAKES, nothing more: the pushed inbox
  // record, the two history folders it pages, and the audiences. `readBump`
  // re-asks at once after a read, a delete or an acknowledgement, as there.
  const [readBump, setReadBump] = useState(0)
  const mailReactions = useMailReactions(slug, toast, () => { setReadBump(n => n + 1); refresh?.() })
  const rawBox = useRecordInbox(slug, readBump).value
  const inbox = useMailboxHistory(slug, rawBox, 'inbox', true, readBump)
  const outbox = useMailboxHistory(slug, rawBox, 'sent', true, readBump)
  const [audBump, setAudBump] = useState(0)
  const aud = usePolled(() => getAudiences(slug), [slug], 5000, audBump)
  // a mail read here, and a request answered here, show so on the click
  const reads = useLocalReads()
  useSubmittedAsks()
  useEffect(() => {
    if (!rawBox) return
    const unread = rawBox.pending.map((m) => m.id)
    settleReadsFromBox(slug, unread)
    mailInboxRead(slug, unread)
  }, [rawBox, slug])

  // a mail a reference named that the loaded window does not hold
  const [looked, setLooked] = useState<{ slug: string; mail: MailEntry }[]>([])

  // requests, exactly the classic mailbox's set: every open one, the eight
  // most recently resolved, and one just submitted until the tree lists it
  const open = openAsks(tree, nodes.values())
  const resolvedAt = (a: AskInfo) => String(a.resolved_at ?? a.at ?? '')
  const done = (tree.asks ?? []).filter(a => !askIsOpen(a))
    .sort((a, b) => (resolvedAt(a) < resolvedAt(b) ? -1 : resolvedAt(a) > resolvedAt(b) ? 1 : 0))
    .slice(-ASK_HISTORY_KEEP)
  const doneIds = new Set(done.map(a => a.id))
  const answered = submittedCards(tree, nodes.values()).filter(a => !doneIds.has(a.id))
    .flatMap(a => { const r = answeredAsk(slug, a); return r ? [r] : [] })
  const askSig = JSON.stringify([open.map(a => [a.id, a.rev, a.at]), done.map(a => [a.id, a.status]), answered.map(a => a.id)])

  // closing a chat revokes on the click: its grant is hidden at once and stays
  // hidden until the audiences read agrees, or the revoke is refused
  const [closing, setClosing] = useState<readonly string[]>([])
  const grants = useMemo(() => aud?.audiences
    ? aud.audiences.filter(g => !(g.grantor === USER && closing.includes(g.grantee))) : null, [aud, closing])
  useEffect(() => {
    if (!aud?.audiences || !closing.length) return
    const held = new Set(aud.audiences.filter(g => g.grantor === USER).map(g => g.grantee))
    if (closing.some(id => !held.has(id))) setClosing(c => c.filter(id => held.has(id)))
  }, [aud, closing])

  // AUDIENCE REQUESTS that wait on the user, each a chat of its own. One the
  // user has just denied is hidden on the click, until the audiences read
  // agrees or the engine refuses.
  const [denying, setDenying] = useState<readonly string[]>([])
  const requests = useMemo(() => ((aud?.requests ?? []) as Record<string, unknown>[])
    .filter(r => r.target === USER && r.currently_at === USER && typeof r.from === 'string' && !denying.includes(r.from))
    .map(r => ({
      from: r.from as string,
      reason: typeof r.reason === 'string' ? r.reason : '',
      at: typeof r.at === 'string' ? r.at : '',
    })), [aud, denying])
  useEffect(() => {
    if (!aud?.requests || !denying.length) return
    const asking = new Set((aud.requests as Record<string, unknown>[]).map(r => r.from))
    if (denying.some(id => !asking.has(id))) setDenying(d => d.filter(id => asking.has(id)))
  }, [aud, denying])

  const [chosen, setChosen] = useState<{ slug: string; peer: string | null }>({ slug, peer: null })
  const sel = chosen.slug === slug ? chosen.peer : null
  const select = useCallback((peer: string | null) => {
    setChosen({ slug, peer })
    remember(slug, peer)
  }, [slug])

  // ⚠ THE OPEN CHAT PAGES ITS OWN HISTORY, AT THE ENGINE (USER 2026-11-24
  // m46fce69c48c9; coordinator m7939b5e5f292: "page at the source"). The two
  // mailbox readers above page the user's WHOLE mailbox, every chat mixed, so
  // a chat's older mail could lie pages of other chats' mail away. An agent's
  // chat and the System chat read `folder=chat&peer=<name>` instead: their
  // newest 50 at once, then 50 more of that chat per page, both directions
  // under one cursor. A project's chat is a thread of several senders and
  // recipients and stays on the mailbox's pages. An engine that does not know
  // the chat folder refuses it, and the chat falls back to the mailbox's pages.
  // ⚠ ONLY THE ENGINE'S OWN REFUSAL COUNTS (coordinator 2026-11-24
  // m5eba9c2e1bf1): a 4xx answer to the first read. A network fault or a 5xx
  // is not "this engine cannot": the chat keeps its own pages, shows the
  // failed read with Retry, and the next read asks again.
  // (refused once, this organization's engine is not asked again while the panel is open: a remote
  // organization may run an older engine than this desktop)
  const [refused, setRefused] = useState<string | null>(null)
  /** the user's own mails taken back from here: hidden on the click, shown again if the engine refuses */
  const [takenBack, setTakenBack] = useState<ReadonlySet<string>>(() => new Set())
  const pagedPeer = sel && refused !== slug && nodes.get(sel)?.kind !== 'project' ? sel : null
  const chatPages = useMailboxHistory(slug, rawBox, 'chat', !!pagedPeer, readBump, undefined, pagedPeer ?? undefined)
  const chatRefused = !!pagedPeer && !chatPages.ready && chatPages.errorStatus != null
    && chatPages.errorStatus >= 400 && chatPages.errorStatus < 500
  useEffect(() => { if (chatRefused) setRefused(slug) }, [chatRefused, slug])
  const ownPages = !!pagedPeer && !chatRefused
  /** the mailbox as one list: with the open chat's own pages and the mails looked up by id, or without them */
  const boxOf = (own: InboxPayload | null | undefined, extra: readonly MailEntry[], head = false) => {
    const inBox = head ? inbox.headBox : inbox.box, outBox = head ? outbox.headBox : outbox.box
    if (!inBox || !outBox) return null
    // unread first, wherever it was read from; a mail is in one list only
    const pending = new Map<string, MailEntry>()
    for (const m of [...inBox.pending, ...(own?.pending ?? [])]) pending.set(m.id, m)
    const delivered = new Map<string, MailEntry>()
    // a message looked up by id: the user's own joins the sent mail (its `to` set by the jump), the rest the received
    const extraIn = extra.filter(m => m.from !== USER), extraOut = extra.filter(m => m.from === USER) as unknown as InboxPayload['sent']
    for (const m of [...extraIn, ...(own?.delivered ?? []), ...inBox.delivered]) if (!pending.has(m.id)) delivered.set(m.id, m)
    const sent = new Map<string, InboxPayload['sent'][number]>()
    // a mail taken back is not in the chat, as it is not on the desk (USER 2026-11-25 m88681ac17bfd)
    const back = new Set([...(own?.sent ?? []), ...outBox.sent]
      .filter(m => (m as { retracted?: boolean }).retracted === true).map(m => m.id))
    for (const m of [...extraOut, ...(own?.sent ?? []), ...outBox.sent]) if (!back.has(m.id) && !takenBack.has(m.id)) sent.set(m.id, m)
    return { pending: [...pending.values()], delivered: [...delivered.values()], sent: [...sent.values()] }
  }
  // ⚠ THE LIST'S ORDER IS THE MAILBOX'S, NEVER THE OPEN CHAT'S (USER 2026-11-25 21:36:27Z mbad35d25d10f
  // "chats reorder when sleected sometimes"). The open chat reads its own pages, which hold its mail older than
  // the mailbox's window; a chat with nothing in that window then had a "last message" only while open, and
  // jumped among the dated chats on the click and back on the next. The order is read without those pages,
  // and without the mailbox's older pages, which a project's chat loads as it opens (coordinator
  // m3854136c7a6e): only new mail changes the order.
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const listBox = useMemo(() => boxOf(null, [], true), [inbox.headBox, outbox.headBox, takenBack])
  const box = useMemo(() => {
    const extra = looked.filter(l => l.slug === slug).map(l => l.mail)
    return ownPages || extra.length || inbox.headBox !== inbox.box || outbox.headBox !== outbox.box
      ? boxOf(ownPages ? chatPages.box : null, extra) : listBox
  },
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [listBox, inbox.box, outbox.box, chatPages.box, ownPages, looked, slug, takenBack])

  const writing = useWriting(nodes)
  const chats = useMemo(() => {
    const input = { nodes, grants, openAsks: open, doneAsks: [...done, ...answered], isRead: (id: string) => readLocally(slug, id), selected: sel, requests }
    const shown = dmChats({ ...input, box })
    if (box === listBox) return shown
    const place = new Map(dmChats({ ...input, box: listBox }).map((c, i) => [c.peer, i]))
    return shown.map((c, i) => ({ c, i })).sort((x, y) => (place.get(x.c.peer) ?? Infinity) - (place.get(y.c.peer) ?? Infinity) || x.i - y.i).map(x => x.c)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [nodes, grants, box, listBox, askSig, reads, sel, slug, requests])
  const current = sel ? chats.find(c => c.peer === sel) ?? null : null
  // a link to the agent whose chat is on screen goes to its desk, not to this chat again (mailboxpref.ts)
  const shownPeer = current?.peer ?? null
  useEffect(() => { setShownChat(slug, shownPeer); return () => setShownChat(slug, null) }, [slug, shownPeer])

  // WHICH CHAT IT OPENS ON, once per org: the one that was open when the panel
  // last closed, in any window (USER 2026-11-26 m96984bdf995c); without one, or
  // when that chat is gone, the one holding the oldest thing that waits on the
  // user (the classic mailbox opens on its oldest unread mail), else none.
  // A jump or an Open chat request names its own chat and wins.
  // Tracks the last consumed `openChat` for this mount+org so clearing the parent's
  // one-shot `openChat` request cannot let the first-open default picker race an
  // in-flight audience grant inside `startChat`.
  const openedChat = useRef<{ slug: string; seq: number } | null>(null)
  const opened = useRef<string | null>(null)
  useEffect(() => {
    if (!box || opened.current === slug) return
    opened.current = slug
    if (sel || jumpTo || openChat || openedChat.current?.slug === slug) return
    let oldest: { peer: string; at: string } | null = null
    for (const c of chats) {
      const first = c.entries.find(e => e.unread)
      if (first && (!oldest || first.at < oldest.at)) oldest = { peer: c.peer, at: first.at }
    }
    const last = remembered(slug)
    const kept = last && chats.some(c => c.peer === last) ? last : null
    // back from the classic mailbox the toggle chooses nothing: the chat that was open, or none
    const pick = resume ? kept : kept ?? oldest?.peer ?? null
    if (pick) select(pick)
  }, [box, slug, chats, sel, jumpTo, openChat, select, resume])


  // A REFERENCE TO ONE MAIL opens the chat that holds it and shows the mail.
  // One outside the loaded window is asked for once, by id, as the classic
  // mailbox asks (`getMailById`), and joins its chat's timeline.
  const [flash, setFlash] = useState<{ key: string; seq: number } | null>(null)
  const jumped = useRef<string | null>(null)
  /** open the chat holding mail `id` and show it there; `peer` names the chat of the user's own mail (it names
   *  no recipient when read back by id); `current` says the asker still wants it when the read comes back */
  const showMail = useCallback((id: string, peer: string | undefined, current: () => boolean) => {
    // a copy the queue made of a message is that message (dm/model.ts folds it)
    for (const c of chats) {
      const e = c.entries.find(x => x.key === id || x.copies?.includes(id))
      if (e) { select(c.peer); setFlash({ key: e.key, seq: Date.now() }); return }
    }
    if (id.startsWith('ask:')) return
    getMailById(slug, 'user', id).then((r) => {
      if (!current()) return
      const mail = r.mail
      if (!mail) { toast(['That message is not in your mailbox any more.']); return }
      // the user's own message joins its chat's sent mail, under the recipient the asker named (View in chat);
      // without one there is no chat to show it in
      const chat = mail.from === USER ? peer : mail.from
      if (!chat) { toast(['That message is not in a chat.']); return }
      const row = mail.from === USER ? { ...mail, to: chat } as MailEntry : mail
      setLooked(old => [...old.filter(l => !(l.slug === slug && l.mail.id === row.id)), { slug, mail: row }])
      select(chat); setFlash({ key: id, seq: Date.now() })
    }).catch((e: Error) => { if (current()) toast([`could not open that message: ${e.message}`]) })
  }, [chats, slug, select, toast])
  useEffect(() => {
    const request = jumpKey(jumpTo, jumpSeq)
    if (!jumpTo || !box || jumped.current === request) return
    jumped.current = request
    if (jumpTo === '@user') return
    let live = true
    showMail(jumpTo, jumpPeer, () => live && jumped.current === request)
    return () => { live = false }
  }, [jumpTo, jumpSeq, jumpPeer, box, showMail])

  const readNow = useCallback((mails: MailEntry[]) => {
    const fresh = mails.filter(m => m.id && !readLocally(slug, m.id))
    if (!fresh.length) return Promise.resolve()
    // one save for the whole chat; every mail shows read on the click
    let save: Promise<unknown> | null = null
    const once = () => save ??= markRead(slug, fresh.map(m => m.id))
    return Promise.all(fresh.map(m => markReadNow(slug, m, once))).then(() => {
      for (const m of fresh) { inbox.acknowledge(m.id); chatPages.acknowledge(m.id) }
      setReadBump(n => n + 1); refresh?.()
    })
  }, [slug, inbox, chatPages, refresh])

  // "Mark read" in a chat row or header menu: uses the exact same read path as
  // viewing the chat, without opening, switching or scrolling anything.
  const [clearedMark, setClearedMark] = useState<{ peer: string; seq: number } | null>(null)
  const selRef = useRef(sel)
  selRef.current = sel
  const markChatRead = useCallback((chat: DmChat) => {
    const unread = chat.entries.filter(e => e.unread && e.mail).map(e => e.mail as MailEntry)
    if (!unread.length) return
    const peer = chat.peer
    readNow(unread)
      .then(() => { if (selRef.current === peer) setClearedMark(c => ({ peer, seq: (c?.seq ?? 0) + 1 })) })
      .catch((e: Error) => toast([`could not mark read: ${e.message}`]))
  }, [readNow, toast])

  // USER m1454e651500e, ruling 2: no confirmation. The existing revoke.
  const revoke = useCallback((peer: string, stays: boolean, target: string) => {
    setLosing(null)
    setClosing(c => c.includes(target) ? c : [...c, target])
    if (!stays && sel === peer) select(null)
    audienceAction(slug, 'revoke', target)
      .then(() => { setAudBump(n => n + 1); refresh?.() })
      .catch((e: Error) => {
        setClosing(c => c.filter(id => id !== target))
        toast([`error: ${e.message}`])
      })
  }, [slug, sel, select, refresh, toast])
  const [asking, setAsking] = useState<{ peer: string; stays: boolean; target: string; lose: string[] } | null>(null)

  const closeChat = useCallback((chat: DmChat) => {
    const rule = dmClose(chat)
    if (!rule.can) return
    if (rule.deny) {
      // closing a chat that is only a request answers it with no: the
      // existing deny, as the classic mailbox's request row calls it
      setDenying(d => d.includes(chat.peer) ? d : [...d, chat.peer])
      if (sel === chat.peer) select(null)
      audienceAction(slug, 'deny', chat.peer, USER)
        .then(() => { setAudBump(n => n + 1); refresh?.() })
        .catch((e: Error) => {
          setDenying(d => d.filter(id => id !== chat.peer))
          toast([`error: ${e.message}`])
        })
      return
    }
    // whose grant goes: the chat's own, or the project an agent's only audience comes through
    const target = rule.revokes ?? chat.peer
    // ⚠ THE ONE CLOSE THAT ASKS (USER 2026-11-23 m0ca89ba635fd): revoking a
    // PROJECT's audience takes it from every agent that reaches the user only
    // through that project. With nobody else affected it does not ask. The
    // question is the app's own dialog (ConfirmModal, as retire and dissolve
    // ask), never the system's.
    if (rule.project) {
      const lose = dmAudienceLoss(nodes, grants, target)
      if (lose.length) { setLosing(null); setAsking({ peer: chat.peer, stays: rule.stays, target, lose }); return }
    }
    revoke(chat.peer, rule.stays, target)
  }, [slug, sel, select, refresh, toast, nodes, grants, revoke])

  // HOVERING A CLOSE THAT REVOKES A PROJECT'S AUDIENCE shows who loses it: the
  // project and the agents that reach the user only through it
  const [losing, setLosing] = useState<readonly string[] | null>(null)
  const closeHover = useCallback((chat: DmChat | null) => {
    const rule = chat ? dmClose(chat) : null
    if (!chat || !rule?.can || !rule.project) { setLosing(null); return }
    const target = rule.revokes ?? chat.peer
    // only the agents who would lose their line are marked, never the project's own row (USER 2026-11-26 m13310210ae7e)
    setLosing(dmAudienceLoss(nodes, grants, target))
  }, [nodes, grants])

  // NEW CHAT SWEEPS OUT OVER THE CHAT LIST (USER 2026-11-24 m740c8cb361d0: "a
  // sweep out from the left side of the panel covering the dms list"). It is
  // part of this panel, in a window of its own too: never a second surface.
  const [picking, setPicking] = useState<'open' | 'closing' | null>(null)
  const mailer = useRef<HTMLDivElement | null>(null)
  /** in a narrow panel the list is an overlay: bring it out, a sweep is in it */
  const showList = useCallback(() => {
    const el = mailer.current
    if (el?.classList.contains('narrow-list') && !el.classList.contains('narrow-list-open')) {
      el.querySelector<HTMLButtonElement>('.mailer-listtoggle')?.click()
    }
  }, [])
  // FORWARD SWEEPS OUT OVER THE CHAT LIST TOO (USER 2026-11-29 14:39:28Z mb59e62f8fe56): the agents list New chat
  // is, with several picks, a note and Send (`DmForward`). One sweep at a time.
  const [forwarding, setForwarding] = useState<{ items: DmForwardItem[]; from: string; done: () => void; seq: number } | null>(null)
  const [fwdSweep, setFwdSweep] = useState<'open' | 'closing' | null>(null)
  const forwardSeq = useRef(0)
  const openPicker = useCallback(() => {
    setFwdSweep(null)
    setPicking('open')
    showList()
  }, [showList])
  const closePicker = useCallback(() => setPicking(p => p ? 'closing' : null), [])
  const startForward = useCallback((from: string, items: DmForwardItem[], done: () => void) => {
    setPicking(null)
    setForwarding({ items, from, done, seq: ++forwardSeq.current })
    setFwdSweep('open')
    showList()
  }, [showList])
  const closeForward = useCallback(() => setFwdSweep(p => p ? 'closing' : null), [])
  // under the sweep the rows are not reachable (set by hand: React 18 has no prop for `inert`)
  const listRows = useRef<HTMLDivElement>(null)
  useEffect(() => {
    if (picking === 'open' || fwdSweep === 'open') listRows.current?.setAttribute('inert', '')
    else listRows.current?.removeAttribute('inert')
  }, [picking, fwdSweep])
  const [stagedReply, setStagedReply] = useState<{ peer: string; object: ComposerObject; seq: number } | null>(null)
  const stageSeq = useRef(0)
  const stageReplyFor = useCallback((peer: string, object: ComposerObject) => {
    const key = dmDraftKey(slug, peer)
    const prev = readComposerDraft(key)
    writeComposerDraft(key, {
      text: prev?.text ?? '',
      attached: prev?.attached ?? [],
      object,
      selections: prev?.selections,
      notice: prev?.notice,
    })
    setStagedReply({ peer, object, seq: ++stageSeq.current })
  }, [slug])
  const startChat = useCallback((id: string, reply?: ComposerObject) => {
    closePicker()
    const node = nodes.get(id)
    const has = chats.find(c => c.peer === id)
    const open = () => {
      if (reply) stageReplyFor(id, reply)
      select(id)
    }
    // it can already write to the user, or cannot be written to: just open it
    if (!node || node.state !== 'live' || has?.grant || has?.topLevel || has?.inherited) { open(); return }
    audienceAction(slug, 'grant', id)
      .then(() => { setAudBump(n => n + 1); refresh?.(); open() })
      .catch((e: Error) => toast([`could not open a chat with ${id}: ${e.message}`]))
  }, [nodes, chats, slug, select, refresh, toast, closePicker, stageReplyFor])

  // a request from outside to open one agent's chat. With `grant` (an inbox link's Open chat, USER
  // 2026-11-25 ma84dfc37f5a6) it is New chat's path: a target without a user audience is granted one
  // first, and a refused grant shows its error and opens nothing. It waits for the audiences read: before
  // it, the chats cannot tell who already holds an audience, and a panel opened by the request has none
  useEffect(() => {
    if (!openChat || (openedChat.current?.slug === slug && openedChat.current.seq === openChat.seq)) return
    if (openChat.grant && grants === null) return
    openedChat.current = { slug, seq: openChat.seq }
    onOpenChatHandled?.(openChat.seq)
    if (openChat.grant) startChat(openChat.peer, openChat.reply)
    else {
      if (openChat.reply) stageReplyFor(openChat.peer, openChat.reply)
      select(openChat.peer)
    }
  }, [openChat, slug, select, startChat, grants, stageReplyFor, onOpenChatHandled])

  // approving a request is the existing grant; it rejects when the engine refuses
  const approve = useCallback((peer: string) =>
    audienceAction(slug, 'grant', peer).then(() => { setAudBump(n => n + 1); refresh?.() }),
  [slug, refresh])
  const agentSettings = onAgentSettings ?? ((id: string) => openSettingsAt({ scope: 'agent', org: slug, agentId: id, over: true }))

  const [query, setQuery] = useState('')
  const q = query.trim().toLowerCase()
  // A PROJECT'S GROUP FOLDS like a ticket's sub-items in the docket: open by
  // default, and a fold is this panel's reading posture, not saved. A search
  // shows through every fold. A fold hides only what is read and not open
  // (USER 2026-11-23 m7de1b3240eb0): an agent with something unread, or with a
  // request waiting, and the chat on screen stay listed under their project.
  const [folded, setFolded] = useState<ReadonlySet<string>>(() => new Set<string>())
  const toggleFold = (project: string) => setFolded(old => {
    const next = new Set(old)
    if (!next.delete(project)) next.add(project)
    return next
  })
  const matches = (c: DmChat) => dmName(c).toLowerCase().includes(q) || c.peer.toLowerCase().includes(q)
  const shown = q ? chats.filter(matches)
    : chats.filter(c => !c.parent || !folded.has(c.parent) || c.peer === sel || c.unread > 0 || c.asks > 0)
  const listed = new Set(shown.map(c => c.peer))
  /** how many of a folded project's chats its row hides */
  const hidden = (c: DmChat) => !q && c.kids > 0 && folded.has(c.peer)
    ? chats.filter(k => k.parent === c.peer && !listed.has(k.peer)).length : 0
  const waiting = dmWaiting(chats)
  const focusAgent = onFocusAgent ? (id: string) => { close(); onFocusAgent(id) } : undefined

  const list = (
    <div className="mailer-list dm-list">
      {/* the rows scroll inside the column, so the sweep covers the column and stays put */}
      <div className="dm-list-rows" role="list" aria-label="Chats" ref={listRows}>
      <div className="dm-list-head">
        <input className="mail-filter dm-search" placeholder="search chats…" aria-label="Search chats"
          value={query} onChange={e => setQuery(e.target.value)} />
        <button type="button" className="iconbtn dm-new" title="New chat" aria-label="New chat"
          onClick={openPicker}><NewChatIcon fontSize="inherit" /></button>
      </div>
      {box == null ? <div className="dim pad">loading…</div>
        : !shown.length ? <div className="dim pad dm-empty-list">{q ? 'no chat matches' : 'no chats yet'}</div>
        : shown.map(c => <DmRow key={c.peer} chat={c} selected={c.peer === sel} losing={!!losing?.includes(c.peer)} toast={toast}
            writing={writing.has(c.peer)}
            child={!!c.parent && listed.has(c.parent)} hidden={hidden(c)}
            onAcquire={c.parent ? () => { approve(c.peer).catch((e: Error) => toast([`error: ${e.message}`])) } : undefined}
            fold={c.kids > 0 ? { folded: folded.has(c.peer), locked: !!q, toggle: () => toggleFold(c.peer) } : undefined}
            onMarkRead={() => markChatRead(c)}
            onOpen={() => select(c.peer)} onClose={() => closeChat(c)} onCloseHover={on => closeHover(on ? c : null)} />)}
      {waiting.unread > 0 && <div className="dm-list-foot">
        <button onClick={() => clearInbox(slug)
          .then(() => { setReadBump(n => n + 1); refresh?.() })
          .catch((e: Error) => toast([`error: ${e.message}`]))}>Mark all read</button>
      </div>}
      </div>
      {picking && <DmNewChat tree={tree} nodes={nodes} refs={refs} open={chats} closing={picking === 'closing'}
        close={closePicker} onClosed={() => setPicking(null)} onPick={startChat} />}
      {fwdSweep && forwarding && <DmForward key={forwarding.seq} slug={slug} tree={tree} nodes={nodes} refs={refs} toast={toast}
        items={forwarding.items} from={forwarding.from} closing={fwdSweep === 'closing'}
        close={closeForward} onClosed={() => { setFwdSweep(null); setForwarding(null) }}
        onSent={(to) => {
          // the selection it came from is spent; each chat it went to has its new bubble at the next read
          forwarding.done(); closeForward()
          setReadBump(n => n + 1); setAudBump(n => n + 1); refresh?.()
          // USER 2026-11-30 m3651f9ed3a31: the chat it went to opens at the forward; with several, the first picked
          // that took it (coordinator); a forward the engine named no id for opens its chat alone
          const first = to[0]
          if (first) {
            if (first.id) showMail(first.id, first.peer, () => true)
            else select(first.peer)
          }
        }} />}
    </div>
  )

  return (
    /* ⚠ STILL "YOUR INBOX", in both views. The ruling changed the panel's shape
       and its icon, not its name; every other place that names it (its
       shortcut, the eye card's menu, the header button) says Inbox, and a
       second name for one panel would be the asymmetry the app avoids. */
    // its agent links open their chats; nowhere else does (agentnav.tsx ChatsWindowLinks)
    <ChatsWindowLinks>
    <PinFrame kind="inbox" title={CHATS_TITLE} panel="settings wide dm-panel" close={close} headerActions={headerActions}>
      <h3><ChatBubbleIcon fontSize="inherit" /> {CHATS_TITLE}</h3>
      <div className="mailpane">
        {/* a chat row, and an agent picked in New chat, close the narrow overlay: the chat they open is behind it */}
        <CollapsibleMailer collapsible listLabel="chat list" list={list} className="dm" rootRef={mailer}
          rowSelector=".dm-row, .dm-newchat .tray-row">
          <div className="mailer-read dm-conv">
            {current
              ? <DmConversation key={current.peer} slug={slug} tree={tree} chat={current} nodes={nodes}
                  writing={writing.has(current.peer)}
                  toast={toast} refs={refs} onFocusAgent={focusAgent} flash={flash}
                  onFlash={key => setFlash({ key, seq: Date.now() })}
                  {...(ownPages ? {
                    ownPages: true, hasMore: chatPages.hasMore, loadingMore: chatPages.loading, loadingOlder: chatPages.loadingOlder, historyMark: `chat|${chatPages.cursor ?? ''}`,
                    onLoadMore: () => chatPages.loadMore(), historyError: chatPages.error, onRetryHistory: () => chatPages.retry(),
                  } : {
                    ownPages: false, hasMore: inbox.hasMore || outbox.hasMore, loadingMore: inbox.loading || outbox.loading,
                    loadingOlder: inbox.loadingOlder || outbox.loadingOlder,
                    historyMark: `${inbox.cursor ?? ''}|${outbox.cursor ?? ''}`,
                    onLoadMore: () => { inbox.loadMore(); outbox.loadMore() }, historyError: inbox.error ?? outbox.error,
                    onRetryHistory: () => { if (inbox.error) inbox.retry(); if (outbox.error) outbox.retry() },
                  })}
                  onClose={() => closeChat(current)}
                  onCloseHover={on => closeHover(on ? current : null)}
                  onApprove={() => approve(current.peer)}
                  onAgentSettings={agentSettings} onViewClassic={onViewClassic}
                  onForward={(items, done) => startForward(current.peer, items, done)}
                  readNow={readNow}
                  onMarkRead={() => markChatRead(current)}
                  markReadSeq={clearedMark?.peer === current.peer ? clearedMark.seq : 0}
                  onDelete={(m) => {
                    if (!m.id || !window.confirm(DELETE_USER_MAIL_CONFIRM)) return
                    deleteUserMail(slug, m.id)
                      .then(() => {
                        inbox.remove(m.id); chatPages.remove(m.id); setLooked(old => old.filter(l => l.mail.id !== m.id))
                        setReadBump(n => n + 1); refresh?.()
                      })
                      .catch((e: Error) => toast([`could not delete mail: ${e.message}`]))
                  }}
                  onUnsend={async (nid, mid) => {
                    // Unsend: immediate (no confirmation), optimistic removal rolled back on refusal
                    setTakenBack(old => new Set(old).add(mid))
                    try {
                      const res = await retractMail(slug, nid, mid)
                      setReadBump(n => n + 1)
                      refresh?.()
                      return res
                    } catch (err) {
                      setTakenBack(old => { const next = new Set(old); next.delete(mid); return next })
                      throw err
                    }
                  }}
                  reactionsOf={mailReactions.reactionsOf}
                  onReact={mailReactions.toggle}
                  stagedReply={stagedReply?.peer === current.peer ? stagedReply : null}
                  onStagedReplyApplied={(seq) => setStagedReply(cur => cur?.seq === seq ? null : cur)}
                  onOpenPresentationReply={(recipient, target) => startChat(recipient, target)}
                  onChanged={() => { setReadBump(n => n + 1); refresh?.() }} />
              : <div className="dm-none">
                  <ChatBubbleIcon fontSize="inherit" />
                  <b>{box == null ? 'Loading your chats…' : chats.length ? 'Pick a chat' : 'No chats yet'}</b>
                  <span className="dim">Every top-level agent and every agent holding an audience with you has a chat here.</span>
                  <button type="button" onClick={openPicker}><NewChatIcon fontSize="inherit" /> New chat</button>
                </div>}
          </div>
        </CollapsibleMailer>
      </div>
      {asking && <ConfirmModal title={`Revoke project ${asking.target}'s audience with you?`}
        body={projectCloseBody(asking.lose)} confirmLabel="Revoke"
        onConfirm={() => revoke(asking.peer, asking.stays, asking.target)} close={() => setAsking(null)} />}
    </PinFrame>
    </ChatsWindowLinks>
  )
}

/** A chat's picture: the agent's model chip or the project's mark, as the
 *  agents list draws them, at the size of a chat row. */
function DmAvatar({ chat }: { chat: DmChat }) {
  // the system is no agent: its own icon, never a letter picture (USER 2026-11-23 m619caab7c62b). The S
  // chip is on its messages (`DmBubble`).
  if (chat.kind === 'system') return <span className="dm-av dm-av-system" aria-hidden="true"><ChipIcon fontSize="inherit" /></span>
  if (chat.node) return <span className="dm-av"><TierChip tier={nodeTierOf(chat.node as CanvasNode)} agentName={chat.peer} /></span>
  return <span className="dm-av dm-av-other" aria-hidden="true" {...dmNameField(chat.peer)}>{chat.peer.replace(/^@/, '').slice(0, 1).toUpperCase() || '?'}</span>
}

/** What the one confirmation says under its title: who else loses the audience. */
export const projectCloseBody = (lose: readonly string[]): string =>
  `${lose.length} agent${lose.length === 1 ? ' reaches' : 's reach'} you only through it and `
  + `${lose.length === 1 ? 'loses its' : 'lose their'} audience too: ${lose.join(', ')}.`

/** the close control's hover and focus, which show who a project's close affects */
const closeHoverProps = (on: (hover: boolean) => void) => ({
  onMouseEnter: () => on(true), onMouseLeave: () => on(false), onFocus: () => on(true), onBlur: () => on(false),
})

/** The agents writing to the user now (`dmWriting`), redrawn when one runs into the cap. */
function useWriting(nodes: ReadonlyMap<string, DmNode>): ReadonlySet<string> {
  const since = useRef<Map<string, number>>(new Map())
  const [, redraw] = useState(0)
  const state = dmWriting(nodes, since.current, Date.now())
  since.current = state.since
  useEffect(() => {
    if (state.next == null) return
    const timer = window.setTimeout(() => redraw(n => n + 1), Math.max(0, state.next - Date.now()) + 50)
    return () => window.clearTimeout(timer)
  }, [state.next])
  return state.peers
}

/** Three dots: the agent is writing a message to the user (Hubchat's own indicator). */
function DmTypingDots() {
  return <span className="dm-typing-dots" aria-hidden="true"><i /><i /><i /></span>
}

function DmRow({ chat, selected, losing, toast, child, hidden, fold, writing, onMarkRead, onOpen, onClose, onCloseHover, onAcquire }: {
  chat: DmChat; selected: boolean; losing: boolean; toast: ToastFn; onMarkRead: () => void; onOpen: () => void; onClose: () => void
  /** the agent is writing to the user now */
  writing: boolean
  onCloseHover: (hover: boolean) => void
  /** listed under its project's row */
  child: boolean
  /** a folded project: how many chats its fold hides (all of them read) */
  hidden: number
  /** a project with chats under it: its fold */
  fold?: { folded: boolean; locked: boolean; toggle: () => void }
  /** an agent listed under a project: grant it its own audience (the existing grant) */
  onAcquire?: () => void
}) {
  const rule = dmClose(chat)
  const name = dmName(chat)
  // a fold never hides anything that waits, so a project's row counts only its own
  const unread = chat.unread, asks = chat.asks
  // THE ROW'S OWN MENU (USER 2026-11-23 mf47548121ae5): what the row does, then
  // "Agent…" or "Project…", the whole menu that node has on the canvas, as a
  // submenu (`nodeMenuAction`, the one every other "Owner…" / "Project…" entry
  // is). Orgtree's own chat is no node and has no such entry.
  const menu = useContextMenu(toast)
  const registry = useAgentNavRegistry()
  const rowMenu = (anchor: Element): MenuEntry[] => {
    const entries = chat.node ? registry?.current?.(chat.peer, anchor) ?? [] : []
    const node = chat.node ? nodeMenuAction(chat.kind === 'project' ? 'Project…' : 'Agent…', anchor, chat.peer, entries, toast) : undefined
    // AN AGENT UNDER A PROJECT can be given its own audience from here (USER
    // 2026-11-23 mb5a815755600): the SAME entry its Agent… submenu has, lifted
    // to the top. Where no canvas supplies that menu, the panel's own grant
    // (the one New chat and Approve use) stands in. It then leaves the group.
    const lifted = entries.find((e): e is MenuItem => isMenuItem(e) && e.label === 'Acquire audience')
    const acquire: MenuEntry | undefined = !onAcquire ? undefined
      : lifted ? lifted
      : { label: 'Acquire audience', title: 'Grant this agent the user audience', onSelect: onAcquire }
    return [
      ...(chat.unread > 0 ? [{ label: 'Mark read', onSelect: onMarkRead }] : []),
      { label: 'Open chat', onSelect: onOpen },
      ...(acquire ? [acquire] : []),
      ...(rule.can ? [{ label: rule.deny ? 'Deny the audience request' : rule.project ? 'Revoke the project\u2019s audience'
        : 'Revoke its audience', onSelect: onClose }] : []),
      // Hubchat's contact block: copy the chat's mention (USER 2026-11-25 m1454b39b8fd0)
      ...(chat.kind !== 'system' ? [agentCopyEntry(anchor, chat.peer, toast)] : []),
      ...(node ? ['sep' as const, node] : []),
    ]
  }
  const last = chat.last
  const asksLabel = `${asks} request${asks === 1 ? '' : 's'} waiting on your answer`
  const unreadLabel = `${unread} unread`
  const requestLabel = `${name} asks for an audience with you`
  let preview: ReactNode = <span className="dm-row-text">No messages yet</span>
  // a resolved request says so in the resolved card's own words (canvas/asks.tsx, NulledAsk)
  if (last?.ask) preview = <><span className="dm-row-q">{askIsOpen(last.ask) ? 'Request ·'
    : last.ask.kind === 'scope' ? 'Decided ·' : 'Answered ·'}</span> <span className="dm-row-text">{askBrief(last.ask)}</span></>
  else if (last?.mail) preview = <>{last.out && <span className="dm-row-you">You:</span>} <span className="dm-row-text">{mailBrief(last.mail)}</span></>
  // it is writing to the user now: Hubchat's "typing…" in the preview's place
  if (writing) preview = <span className="dm-row-typing" role="status"><DmTypingDots /> typing…</span>
  // the request is what this chat is about until it is answered
  if (chat.request) preview = <><span className="dm-row-q">Audience request{chat.request.reason ? ' ·' : ''}</span> <span className="dm-row-text">{brief(chat.request.reason)}</span></>
  return (
    <div role="listitem"
      className={'dm-row' + (selected ? ' sel' : '') + (unread ? ' unread' : '') + (asks ? ' asks' : '')
        + (child ? ' dm-child' : '') + (fold ? ' dm-parent' : '')
        + (chat.request ? ' request' : '') + (losing ? ' losing' : '')
        + (chat.live || chat.kind === 'system' || chat.kind === 'other' ? '' : ' off')}
      data-dm-chat={chat.peer} data-dm-parent={child ? chat.parent ?? undefined : undefined}
      {...(chat.node ? agentTooltipProps(chat.peer) : {})}
      onContextMenu={(e: ReactMouseEvent<HTMLDivElement>) => { const anchor = e.currentTarget; menu.open(e, () => rowMenu(anchor)) }}
      onClick={onOpen}>
      {/* the docket's fold arrow: its own target, so the row still opens the chat */}
      {fold && <button type="button" className={'dm-fold' + (fold.folded && !fold.locked ? ' folded' : '')} disabled={fold.locked}
        aria-expanded={!fold.folded || fold.locked}
        title={fold.locked ? `showing every match while you search`
          : fold.folded ? `show the ${hidden} agent${hidden === 1 ? '' : 's'} hidden under ${name}`
            : `hide the agents under ${name} that have nothing unread`}
        onClick={(e) => { e.stopPropagation(); fold.toggle() }}>▾</button>}
      <DmAvatar chat={chat} />
      <div className="dm-row-main">
        <div className="dm-row-l1">
          {/* no tooltip of its own: the whole row shows the agent link's hover (USER 2026-11-24 mc6fd4b5153a7, m2840ae420194) */}
          <button type="button" className="dm-row-name" aria-current={selected || undefined} {...dmNameField(chat.peer)}
            aria-label={`Open the chat with ${name}`}>{name}</button>
          {(chat.request?.at || last) && <ListAge at={chat.request?.at || last!.at} />}
        </div>
        <div className="dm-row-l2">
          <span className="dm-row-prev">{preview}</span>
          {chat.request && <span className="dm-badge dm-badge-request" role="img" title={requestLabel} aria-label={requestLabel}><HearingIcon fontSize="inherit" /></span>}
          {asks > 0 && <span className="dm-badge dm-badge-asks" role="img" title={asksLabel} aria-label={asksLabel}>?</span>}
          {unread > 0 && <span className="dm-badge" role="img" title={unreadLabel} aria-label={unreadLabel}>{unread}</span>}
        </div>
      </div>
      {rule.can && <button type="button" className="chip-x dm-row-close" title={rule.title}
        aria-label={`Close the chat with ${name}`} {...closeHoverProps(onCloseHover)}
        onClick={(e) => { e.stopPropagation(); onClose() }}><CloseIcon fontSize="inherit" /></button>}
      {/* a click in the menu is not a click on the row */}
      <span onClick={(e) => e.stopPropagation()}>{menu.node}</span>
    </div>
  )
}

/** Why this chat exists, as the chip beside its name. */
function DmStanding({ chat, onFocusAgent }: { chat: DmChat; onFocusAgent?: (id: string) => void }) {
  // the projects its audience comes through, each the project link every
  // reference to a project is (its icon, its colour, its menu)
  const projects = chat.via.map((p, i) => <Fragment key={p}>{i > 0 && ', '}
    <NodeLink id={p} tier="project" onFocus={onFocusAgent ? (id) => onFocusAgent(id) : undefined} /></Fragment>)
  const inheritedTitle = chat.via.length ? `Inherited from project ${chat.via.join(', ')}\n${audienceGrantTooltip(USER)}` : undefined
  // every chip here has the audience badge's box (`.aud-badge`: its spacing,
  // padding and shape), USER 2026-11-23 mae2b1aa37a9b
  // the chat is named System: a chip saying so again would be noise
  if (chat.kind === 'system') return null
  return <>
    {chat.topLevel && <span className="badge dim aud-badge dm-standing dm-top" title="A top-level agent: it always has a direct line to you">top-level</span>}
    {/* the desk header's own user-audience badge and words (HeldAudienceChips, canvas/desk.tsx) */}
    {chat.grant && <span className="badge free aud-user aud-badge" title={audienceGrantTooltip(USER)}>
      <HearingIcon fontSize="inherit" /> audience</span>}
    {/* its own grant overrides the label: what it also has through a project is an aside */}
    {chat.grant && chat.via.length > 0 && <span className="dm-via-projects" title={inheritedTitle}>(and via {projects})</span>}
    {!chat.grant && chat.via.length > 0 && <>
      <span className="badge free aud-user aud-badge" tabIndex={0} title={inheritedTitle}
        aria-label={`Inherited from project ${chat.via.join(', ')}`}>
        <HearingIcon fontSize="inherit" /> audience</span>
      <span className="dm-via-projects">via {projects}</span>
    </>}
    {chat.node && !chat.live && <span className="badge dim aud-badge dm-standing" title="This agent is retired: it cannot be written to">retired</span>}
    {!chat.node && !isHubAddress(chat.peer) && <span className="badge dim aud-badge dm-standing"
      title="This sender is not an agent of this organization's tree now">no audience</span>}
  </>
}

function DmConversation({ slug, tree, chat, nodes, toast, refs, onFocusAgent, flash, onFlash, writing, ownPages, hasMore, loadingMore, loadingOlder, historyMark,
  onLoadMore, historyError, onRetryHistory, onClose, onCloseHover, onApprove, onAgentSettings, onViewClassic, onForward, readNow, onMarkRead, markReadSeq, onDelete, onUnsend, reactionsOf, onReact, stagedReply, onStagedReplyApplied, onOpenPresentationReply, onChanged }: {
  slug: string; tree: TreePayload; chat: DmChat; nodes: Map<string, DmNode>
  toast: ToastFn; refs: RefRoutes
  onFocusAgent?: (id: string) => void
  flash: { key: string; seq: number } | null
  /** where the mailbox's history stands (its next-page cursors): it changes when a page has arrived */
  historyMark: string
  /** every page is this chat's own mail (paged at the engine); false: the mailbox's pages, every chat mixed */
  ownPages: boolean
  /** the agent is writing a message to the user now: three dots under the last message */
  writing: boolean
  /** show this entry of the chat: scroll it into view and mark it */
  onFlash: (key: string) => void
  hasMore: boolean; loadingMore: boolean; onLoadMore: () => void
  /** an older page is on its way: never the regular read of the newest mail (usemailhistory `loadingOlder`) */
  loadingOlder: boolean
  historyError: string | null; onRetryHistory: () => void
  onClose: () => void
  onCloseHover: (hover: boolean) => void
  /** grant this chat's pending audience request */
  onApprove: () => Promise<unknown>
  onAgentSettings: (id: string) => void
  onViewClassic?: (mailId: string) => void
  /** forward these messages of this chat to other chats (the panel's Forward sweep); `done` once they went */
  onForward?: (items: DmForwardItem[], done: () => void) => void
  readNow: (mails: MailEntry[]) => Promise<unknown>
  /** explicit "Mark read" on this chat from row or header menu */
  onMarkRead: () => void
  /** increments after explicit "Mark read" succeeds on this open chat, clearing `.dm-newmark` without scrolling */
  markReadSeq: number
  onDelete: (m: MailEntry) => void
  /** unsend the user's own undelivered mail from own agent or project `nid` */
  onUnsend: (nid: string, mid: string) => Promise<RetractResult>
  reactionsOf?: (m: { id?: string; reactions?: MailReaction[] }) => readonly MailReaction[] | undefined
  onReact?: (m: { id?: string; reactions?: MailReaction[] }, emoji: string, currentlyMine: boolean) => void
  stagedReply?: { peer: string; object: ComposerObject; seq: number } | null
  onStagedReplyApplied?: (seq: number) => void
  onOpenPresentationReply?: (recipient: string, target: ComposerObject) => void
  onChanged: () => void
}) {
  const peer = chat.peer
  const name = dmName(chat)
  const rule = dmClose(chat)
  /** everything of this chat the mailbox has loaded, oldest first */
  const all = chat.entries
  const active = useWindowActive()

  // WHERE THE UNREAD MAIL BEGAN when the chat opened: the "new messages" line
  // stays there while the chat is on screen, though the mail below it is read
  // as soon as it is seen. Explicit "Mark read" clears it without scrolling.
  const [newFrom, setNewFrom] = useState(() => all.find(e => e.unread && e.mail)?.key ?? null)
  useEffect(() => { if (markReadSeq > 0) setNewFrom(null) }, [markReadSeq])

  // ONLY A WINDOW OF IT IS DRAWN (DM_PAGE): the newest page when the chat
  // opens, wide enough to hold where the unread mail begins. `older` widens it.
  const [shown, setShown] = useState(() => {
    const from = all.findIndex(e => e.unread)
    return Math.max(DM_PAGE, from < 0 ? 0 : all.length - from + 5)
  })
  // A CONTEXT MENU STAYS OPEN while messages, the typing dots and checks arrive (USER 2026-11-25 m1f747c2836f9):
  // while one is open the window keeps its first row, widening instead of sliding (a dropped row above makes the
  // browser's scroll anchoring scroll the timeline, which closes the menu: measured in the alpha.1 kit), and a
  // chat at its newest message holds still (below), going to the newest message when the menu closes
  const menuOpen = useContextMenuOpen()
  // (the chat's feed: see THE CHAT FOLLOWS ITS NEWEST MESSAGE below)
  const scroller = useRef<HTMLDivElement | null>(null)
  const afterScroll = useRef<() => void>(() => {})
  // (a menu open: the chat holds still, see `heldFirst` above, and goes to the newest message when it closes)
  const feed = useSurfaceFeed({ identity: `${slug}/${peer}`, rows: '[data-dm-entry], .dm-newmark',
    rowId: row => row.dataset.dmEntry ?? (row.classList.contains('dm-newmark') ? NEW_MARK : ''),
    holds: menuOpen ? MENU_HOLD : NO_HOLD, onScroll: () => afterScroll.current() })
  const { scroller: bindScroller, content: bindContent, open: openFeed, changed: feedChanged, follow: followFeed, rev: feedRev,
    reveal: revealFeed, step: stepFeed, canTrim: feedCanTrim, state: feedState } = feed
  const setScroller = useCallback((el: HTMLDivElement | null) => { scroller.current = el; bindScroller(el) }, [bindScroller])
  // NO ROW IS DROPPED ABOVE A READER either (the follow-bottom design, user 2026-12-08 mf364dac5fa5f: old rows go
  // only while the feed follows): while the reader reads above the newest message the window keeps its first row
  // too, and slides again once the chat follows. The feed keeps the reader's row through what changes around it,
  // but a row dropped above for a row added below can leave the timeline exactly as tall as it was.
  const keepFirst = menuOpen || !feed.following
  const heldFirst = useRef<string | null>(null)
  if (!keepFirst) heldFirst.current = null
  else if (heldFirst.current === null) heldFirst.current = all[Math.max(0, all.length - shown)]?.key ?? null
  const heldAt = heldFirst.current === null ? -1 : all.findIndex(e => e.key === heldFirst.current)
  const start = Math.max(0, heldAt >= 0 ? Math.min(heldAt, all.length - shown) : all.length - shown)
  const entries = useMemo(() => (start ? all.slice(start) : all), [all, start])

  // Seeing a chat reads it: its unread mail is marked read while the window
  // has the user. A save that was refused is not tried again on its own.
  const tried = useRef(new Set<string>())
  const unread = all.filter(e => e.unread && e.mail && !tried.current.has(e.key)).map(e => e.mail as MailEntry)
  const unreadSig = unread.map(m => m.id).join('|')
  useEffect(() => {
    if (!active || !unread.length) return
    for (const m of unread) tried.current.add(m.id)
    readNow(unread).catch((e: Error) => toast([`could not mark read: ${e.message}`]))
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [active, unreadSig])

  // the messages the next send answers (the bubbles' Reply), oldest first
  // (kept with the unsent text while the app runs: composerdrafts.ts)
  const draftKey = dmDraftKey(slug, peer)
  const mountedRef = useRef(true)
  useEffect(() => { mountedRef.current = true; return () => { mountedRef.current = false } }, [])
  const [replyIds, setReplyIds] = useState<string[]>(() => readDraftList(draftKey))
  useEffect(() => { writeDraftList(draftKey, replyIds) }, [draftKey, replyIds])
  const replies = replyIds.map(id => all.find(e => e.key === id)?.mail).filter((m): m is MailRow => !!m)
  // the desk's urgent option, for an agent in Do Not Disturb; one send, like a notice
  const [urgent, setUrgent] = useState<UrgentAgentMail | undefined>(() => readDraftUrgent(draftKey))
  useEffect(() => { writeDraftUrgent(draftKey, urgent) }, [draftKey, urgent])
  // A PROJECT CHAT'S MEGAPHONE (USER 2026-11-25 m12fea20d9690: "project
  // messageboxes need the megaphone toggle like on their desk"): the desk's
  // button, recipients, route, urgent option and "may not be read" hint.
  const project = chat.kind === 'project' && chat.live ? chat.node as CanvasNode | null : null
  const castTo = useMemo(() => project ? projectBroadcastRecipients(project) : [], [project])
  const castDnd = useDndRecipients(slug, castTo)
  const [megaphone, setMegaphone] = useState(false)
  const broadcast = useMemo(() => project ? { project: peer, members: castTo.length, inbox: true, onArmed: setMegaphone } : undefined,
    [project, peer, castTo.length])
  const unheard = !!project && !megaphone
    && !inboxListened(peer, tree.watchdogs ?? [], listenersLive(nodes as unknown as ReadonlyMap<string, CanvasNode>))
  const stageObjectBox = useRef<((target: ComposerObject) => void) | null>(null)
  useEffect(() => {
    if (!stagedReply) return
    stageObjectBox.current?.(stagedReply.object)
    onStagedReplyApplied?.(stagedReply.seq)
  }, [stagedReply, onStagedReplyApplied])
  const projectPresentationRecipient = (target: ComposerObject): string | null => {
    if (chat.kind !== 'project' || target.kind !== 'document') return null
    const recipient = target.sender
    if (!recipient || recipient.startsWith('@') || recipient === peer) return null
    const targetNode = nodes.get(recipient)
    if (targetNode?.kind === 'project') return null
    const state = target.presenterState ?? targetNode?.state
    return state === 'live' ? recipient : null
  }
  const [replyError, setReplyError] = useState('')
  const boxRef = useRef<HTMLDivElement>(null)
  const addReply = (m: MailRow) => {
    if (!m.id) { setReplyError('This message has no durable reply reference yet.'); return }
    if (replyIds.length >= 50 && !replyIds.includes(m.id)) { setReplyError('A multi-reply can answer at most 50 messages.'); return }
    setReplyError('')
    setReplyIds(ids => ids.includes(m.id) ? ids : [...ids, m.id])
    boxRef.current?.querySelector<HTMLTextAreaElement>('textarea')?.focus()
  }
  useEsc(useCallback(() => setReplyIds([]), []), replyIds.length > 0)
  // SELECTED MESSAGES, in the order they were picked: Hubchat's selection, as it is there (USER 2026-11-29
  // 14:57:14Z m350d24bf7543, point 2 "several now in orgtree"; its src/components/Conversation.tsx `sel`,
  // `toggleSel` and `.selbar`, MessageView.tsx Ctrl+click and Select). Ctrl+click a message or take Select
  // from its menu; the bar over the message box replies to or forwards them all, and Escape clears them.
  const [picked, setPicked] = useState<string[]>([])
  const toggleSel = useCallback((key: string) => setPicked(s => s.includes(key) ? s.filter(k => k !== key) : [...s, key]), [])
  useEsc(useCallback(() => setPicked([]), []), picked.length > 0)

  // THE CHAT FOLLOWS ITS NEWEST MESSAGE through the follow-bottom module every feed shares (lib/followbottom.ts;
  // docs/agents/desktop-and-renderer.md, "Feeds that follow their newest item"; user 2026-12-08 mf364dac5fa5f).
  // That decision replaces "use the same sticky logic that hubchat uses" (USER 2026-11-25 m279ace747448): Hubchat
  // itself moved to this module, so the two still do the same. The module alone writes the timeline's scrollTop.
  // At the end it keeps the newest message in view (a message, the typing row, a picture that loads late); while
  // the reader reads it keeps the row they are on (an older page, a picture above). A jump is `feed.reveal`, the
  // first placement `feed.open`, "to the newest" `feed.follow`, a step of the keyboard walk `feed.step`.
  // It took over from `pinned` / `jumpHold` / `far`: pinned again whenever the view was within 80 px of the end
  // (so a small scroll up was pulled back by the next message), two writers (a layout effect and a
  // ResizeObserver), an older-page anchor of its own, and bare scrollIntoView calls.
  // The jump button shows while the reader reads and the end is further than the blank padding under the last
  // message, or something new is below, or a jump holds its message (it was: 80 px or more from the end;
  // @coordinator-opus m66f9dc335c98 on the user's "visible while not stuck").
  const toBottom = () => followFeed()
  const count = entries.length
  // WHICH messages the chat holds, not the array that carries them: every five-second read hands over a new
  // array of the same messages (4.8.0 gate: an effect on that reference moved a reader near the end each time,
  // and the DM-panel kit's click on an answer landed on Skip). What grows in place (a picture, a resolved card)
  // reaches the module through its own size observer on the timeline and its content.
  // ⚠ The effect runs on the chat's messages (`heldKeys`), never only on how many rows are drawn: a long chat
  // draws a fixed window of DM_PAGE rows, so a new message did not change that number and the view was left
  // behind (measured).
  const heldKeys = useMemo(() => all.map(e => e.key).join('\n'), [all])
  const opened = useRef<string | null>(null), known = useRef<Set<string>>(new Set())
  useLayoutEffect(() => {
    const el = scroller.current
    if (!el) return
    const keys = all.map(e => e.key)
    if (opened.current !== peer) {
      opened.current = peer; known.current = new Set(keys)
      // it opens where what waits on the user begins: the first unread mail (its "new messages" line 80 px under
      // the top edge), else the first open request (read from its first question down), else at the newest
      // message. When everything after that fits, it is the end: the chat follows from there.
      const ask = el.querySelector<HTMLElement>('.dm-ask.open')?.dataset.dmEntry
      if (newFrom && el.querySelector('.dm-newmark')) openFeed({ mark: NEW_MARK, offset: 80 })
      else if (ask) openFeed({ mark: ask, offset: 80 })
      else openFeed()
      return
    }
    // the messages that are new at the end (never an older page's): what the jump button counts for a reader
    let last = -1
    for (let i = keys.length - 1; i >= 0 && last < 0; i--) if (known.current.has(keys[i]!)) last = i
    const arrived = last < 0 ? [] : keys.slice(last + 1)
    known.current = new Set(keys)
    feedChanged({ arrived })
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [heldKeys, count, peer, replies.length, writing, menuOpen])
  // OLDER MESSAGES COME BY THEMSELVES AS THE TOP COMES NEAR, a page at a time,
  // and what is on screen stays where it is (USER 2026-11-24 m5004af1477b1:
  // "clicking load older messages at the top makes it immediately jump ...
  // instead of staying in place. also it should just load them automatically
  // on scroll lazily"). Hubchat's way (its Conversation.tsx, 22202d7): the
  // anchor is the first message in view and how far below the top it sits; it
  // is put back there when the older rows are in, however the rest changed.
  // First the loaded mail not drawn yet, then the mailbox's next page. (The row in view is kept by the feed, as
  // every row a reader is on: `asking` only says that older rows are on their way for a reader up in the chat.)
  const asking = useRef<{ page: boolean; mark: string; at: number } | null>(null)
  const idle = useRef(0)
  const before = useRef(0)
  /** the history's mark when a page was asked for; null while none is on its way.
   *  ⚠ A page "has arrived" when the mark has moved, never when `loadingMore` was
   *  seen to go true and false: React may draw a request and its answer in one
   *  render, and a chain that waited to see `true` stopped there (measured). */
  const asked = useRef<string | null>(null)
  /** "loading older messages…" shows only while an older page is on its way (`loadingOlder`: never the regular
   *  read of the newest mail, which made the browser's scroll anchoring scroll the chat under an open menu,
   *  alpha.1 kit 22a) and only in a chat that fills its view: one that does not reads its older pages by
   *  itself, and its row flickered there every second (4.7.0-alpha.5, USER 2026-11-25 mc186df41cb3c). The row
   *  is an overlay that takes no room (dm.css .dm-older), so it never moves the chat either. ⚠ It once read
   *  `loading && asked`: a regular read that replaced the page on its way left the chat "asking" for good,
   *  and every later read (each new mail, each send: m8e421f3791ee) drew the row (measured, dmpanel.test.tsx). */
  const [fills, setFills] = useState(false)
  useLayoutEffect(() => {
    const el = scroller.current, now = !!el && el.scrollHeight > el.clientHeight + 1
    if (now !== fills) setFills(now)
  })
  const state = useRef({ start, hasMore, loadingMore, historyError, count: all.length, mark: historyMark, ownPages })
  state.current = { start, hasMore, loadingMore, historyError, count: all.length, mark: historyMark, ownPages }
  const onLoadMoreRef = useRef(onLoadMore)
  onLoadMoreRef.current = onLoadMore
  const older = useCallback((byHand: boolean, slow = false) => {
    const el = scroller.current, now = state.current
    if (!el) return
    if (byHand) idle.current = 0
    if (asking.current && Date.now() - asking.current.at < 10000) return
    const page = now.start === 0
    // A VIEW THE CHAT DOES NOT FILL YET keeps asking until it overflows or the
    // history ends (USER 2026-11-24 m97cb021011a2): `nearTop` holds for it
    // too. ⚠ The mailbox's history is every chat's, so a chat with little
    // mail of its own would otherwise read the whole mailbox at once just by
    // being opened: after IDLE_PAGES pages in a row that held nothing of this
    // chat a full view waits for the reader, and one that does not scroll
    // goes on a page at a time (`slow`, the effect below), never stuck.
    // (a chat's own pages always hold its mail: a page that brought nothing new only repeated what the
    // mailbox's first window already held, so it never counts against the chat)
    if (page && (!now.hasMore || now.loadingMore || now.historyError || (!slow && !now.ownPages && idle.current >= IDLE_PAGES))) return
    // at the newest message the view stays there; anywhere else the row in view holds (the feed does both)
    asking.current = feedState()?.mode === 'reading' ? { page, mark: now.mark, at: Date.now() } : null
    if (!page) { setShown(n => n + DM_PAGE); return }
    before.current = now.count
    asked.current = now.mark
    onLoadMoreRef.current()
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])
  useLayoutEffect(() => {
    const a = asking.current
    // held until the older rows are in: the window widened in this commit, or the page has arrived
    if (a && (!a.page || (a.mark !== historyMark && !loadingMore))) asking.current = null
  })
  const nearTop = useCallback((byHand: boolean) => {
    const el = scroller.current
    if (el && el.scrollTop < NEAR_TOP) older(byHand)
  }, [older])
  // when the chat opens, each time older rows are in, and when its history turns out to have more (a
  // chat's own first page answers after the chat is drawn): go on while the top is near
  useEffect(() => { nearTop(false) }, [nearTop, shown, hasMore, ownPages])
  // a taller view (the window resized, the panel popped out) may not be full any more
  useEffect(() => {
    const el = scroller.current
    if (!el || typeof ResizeObserver === 'undefined') return
    const watch = new ResizeObserver(() => nearTop(false))
    watch.observe(el)
    return () => watch.disconnect()
  }, [nearTop])
  // a page has arrived (or its read failed): count it, and go on while the top is near
  useEffect(() => {
    if (asked.current === null || loadingMore) return
    if (historyError) { asked.current = null; return }
    if (asked.current === historyMark) return
    asked.current = null
    idle.current = state.current.count > before.current ? 0 : idle.current + 1
    nearTop(false)
  }, [loadingMore, historyMark, historyError, nearTop])
  // ⚠ NEVER A CHAT THAT SILENTLY CANNOT REACH ITS HISTORY (coordinator
  // 2026-11-24 m7939b5e5f292): a view that does not scroll gives the reader
  // nothing to scroll, so after the pages above it reads on by itself, slowly.
  useEffect(() => {
    if (loadingMore || !hasMore || historyError || start > 0) return
    const el = scroller.current
    if (!el || el.scrollHeight > el.clientHeight + 1 || idle.current < IDLE_PAGES) return
    const timer = window.setTimeout(() => older(false, true), dmTiming.slowPageMs)
    return () => window.clearTimeout(timer)
  }, [loadingMore, hasMore, historyError, start, all.length, historyMark, older])
  // after the feed has dealt with a scroll event
  afterScroll.current = () => {
    nearTop(true)
    // back at the newest message, a long scroll-back is let go again (Hubchat's trim): only while the feed
    // follows with nothing held
    if (shown > DM_TRIM_AT && !asking.current && !seek && feedCanTrim()) setShown(DM_TRIM_KEEP)
  }
  // a mail outside the drawn window that must be shown (a jump, a quote): widen to it
  useEffect(() => {
    if (!flash) return
    const at = all.findIndex(e => e.key === flash.key)
    if (at >= 0 && at < start) setShown(all.length - at + 5)
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [flash])

  // A QUOTE FINDS ITS ORIGINAL IN THIS CHAT (USER 2026-11-24 m463138266d06,
  // me65c2c6116dc): the message is shown here, also one the mailbox has not
  // loaded yet, which is read a page at a time until it is in. Only when the
  // history ends without it does the click do what it does elsewhere.
  const [seek, setSeek] = useState<{ id: string; pages: number; elsewhere?: () => void } | null>(null)
  const holds = (id: string) => all.find(e => e.key === id || e.copies?.includes(id))
  const locateMail: LocateMail = (id, from, elsewhere) => {
    const hit = holds(id)
    if (hit) return () => onFlash(hit.key)
    // an older message of this conversation: the user's own, the agent's, or any in a project's thread
    const ours = from === USER || from === 'user' || from === peer || chat.kind === 'project'
    return ours && hasMore ? () => setSeek({ id, pages: 0, elsewhere }) : null
  }
  /** what a quoted mail this chat holds is about, for a quote whose stored text is empty (a picture-only
   *  message): its files, as its row in the list names it */
  const describeMail = (id: string) => { const m = holds(id)?.mail; return m ? mailBrief(m) : '' }
  useEffect(() => {
    if (!seek) return
    const hit = holds(seek.id)
    if (hit) { setSeek(null); onFlash(hit.key); return }
    if (loadingMore) return
    if (historyError || !hasMore || seek.pages >= SEEK_PAGES) {
      setSeek(null)
      if (seek.elsewhere && !historyError) seek.elsewhere()
      else toast([historyError ? 'Could not load older mail to find that message.' : 'That message is not in this chat\u2019s history any more.'])
      return
    }
    setSeek({ ...seek, pages: seek.pages + 1 })
    onLoadMore()
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [seek, all, hasMore, loadingMore, historyError])

  // a reference jumped here: bring that bubble into view, once per request
  const flashed = useRef<number | null>(null)
  useLayoutEffect(() => {
    if (!flash || flashed.current === flash.seq) return
    // by its own attribute, not a selector: a mail id is not an identifier
    // a jump the reader asked for: the feed holds that message there, also when it is the newest one, until the
    // reader scrolls, sends or presses the jump button (false: the bubble is not drawn yet)
    if (!revealFeed(flash.key, { block: 'center' })) return
    flashed.current = flash.seq
  }, [flash, count, revealFeed])

  // ⌨ SHIFT+TAB WALKS THE BUBBLES, as in Hubchat (USER 2026-11-24 m3018ae8d050f; ported from Hubchat's
  // src/components/Conversation.tsx: `show`, `leaveHl`, `backToBox`, `menuOnHl`, `keys` and the
  // `growFrom` effect). From the message box the first Shift+Tab highlights the newest message and the
  // focus moves to the timeline, so R and the other keys never type into the box; Shift+Tab goes
  // older, Tab newer, Tab past the newest and Escape go back to the box, R replies. Only bubbles
  // count: no day lines, "new messages" line, request cards or typing row.
  const [hl, setHl] = useState<string | null>(null)
  const hlRef = useRef(hl)
  hlRef.current = hl
  const walk = useMemo(() => entries.filter(e => e.mail), [entries])
  /** the oldest drawn message the walk stood on when it asked for older ones */
  const growFrom = useRef<string | null>(null)
  const showHl = useCallback((key: string) => {
    setHl(key)
    // the reader's own scrolling with the keys: a step up reads there, a step back down to the newest message
    // follows again
    stepFeed(key)
  }, [stepFeed])
  const leaveHl = useCallback(() => { growFrom.current = null; setHl(null) }, [])
  const backToBox = useCallback(() => {
    leaveHl()
    boxRef.current?.querySelector<HTMLTextAreaElement>('textarea')?.focus()
  }, [leaveHl])
  // Escape takes only the highlight (the panel's own Escape is under it on the stack)
  useEsc(backToBox, hl !== null)
  // the right-click menu of the highlighted message, from the keyboard (Menu key, Shift+F10)
  const menuOnHl = () => {
    const view = scroller.current?.getBoundingClientRect()
    const bubble = [...(scroller.current?.querySelectorAll<HTMLElement>('[data-dm-entry]') ?? [])]
      .find(r => r.dataset.dmEntry === hlRef.current)?.querySelector<HTMLElement>('.dm-bubble')
    if (!bubble || !view) return
    const r = bubble.getBoundingClientRect()
    bubble.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true,
      clientX: Math.round(r.left + 24), clientY: Math.round(Math.min(Math.max(r.top, view.top) + 24, view.bottom - 8)) }))
  }
  const chord = (e: ReactKeyboardEvent) => e.nativeEvent.isComposing || e.ctrlKey || e.altKey || e.metaKey
  /** in the message box: the first Shift+Tab (a key the mentions menu took is not ours) */
  const boxKeys = (e: ReactKeyboardEvent<HTMLDivElement>) => {
    if (chord(e) || e.defaultPrevented || hlRef.current) return
    if (e.key !== 'Tab' || !e.shiftKey || !(e.target as HTMLElement).matches('textarea')) return
    const last = walk[walk.length - 1]
    if (!last) return
    e.preventDefault()
    showHl(last.key)
    scroller.current?.focus({ preventScroll: true })
  }
  /** on the timeline, while a message is highlighted */
  const walkKeys = (e: ReactKeyboardEvent<HTMLDivElement>) => {
    const cur = hlRef.current
    if (chord(e) || !cur) return
    const i = walk.findIndex(x => x.key === cur)
    if (i < 0) { leaveHl(); return }
    if (e.key === 'Tab') {
      e.preventDefault(); growFrom.current = null
      if (e.shiftKey) {
        if (i > 0) showHl(walk[i - 1]!.key)
        // at the oldest drawn one: ask for the older ones now (scrolling to it may not move anything, so
        // the scroll handler would not), and step onto the one before once it is in
        else if (start > 0 || hasMore) { growFrom.current = walk[0]!.key; older(true) }
      } else if (i < walk.length - 1) showHl(walk[i + 1]!.key)
      else backToBox()
    } else if (e.key === 'ContextMenu' || (e.key === 'F10' && e.shiftKey)) {
      e.preventDefault(); menuOnHl()
    } else if (e.key.length === 1 && e.key.toLowerCase() === 'r') {
      e.preventDefault()
      const target = walk[i]!
      if (canReplyTo(target, target.mail!)) addReply(target.mail!)
      backToBox()
    }
  }
  useEffect(() => {
    const from = growFrom.current
    if (!from || !hlRef.current || walk[0]?.key === from) return
    growFrom.current = null
    const j = walk.findIndex(x => x.key === from)
    if (j > 0) showHl(walk[j - 1]!.key)
  }, [walk, showHl])
  const walked = hl ? walk.find(x => x.key === hl) : undefined
  const walkSaid = walked?.mail ? `${walked.out ? 'You' : walked.via ?? name}: ${mailBrief(walked.mail).slice(0, 200)}` : ''

  // what this chat's loaded messages say, oldest first: its @ menu ranks what they mention first (the
  // messages in the view, never a fetch for it)
  const chatTexts = useCallback((): string[] => {
    const out: string[] = []
    for (const e of all) {
      const text = e.mail ? mailRowCopyText(e.mail as CopyableMailRow, PROFILE) : ''
      if (text) out.push(text)
    }
    return out
  }, [all])

  const headMenu = useContextMenu(toast)
  // the user's transfers by message: progress on the bubbles that carry them (USER 2026-11-25 m1454b39b8fd0)
  const transfers = useMessageTransfers(slug, 'user')
  // the message box's handles: a file dropped on the chat, a discarded message put back
  const dropAttach = useRef<((file: File) => void) | null>(null)
  // the message box's sketch opener (docs/sketches.md): a picture here opens Sketch on it / Edit sketch in it
  const sketchOpen = useRef<SketchOpener | null>(null)
  const restoreBox = useRef<((sent: RestoreComposerPayload) => void) | null>(null)
  const composerEmpty = useRef<(() => boolean) | null>(null)
  // DROPPING FILES ON THE CHAT ATTACHES THEM (Hubchat Composer: "files dropped on the chat join the
  // attachments"; USER 2026-11-25 m1454b39b8fd0): the box's own rules, as a pasted file; and never the
  // browser's navigate-away
  const dropProps = {
    onDragOver: (e: ReactDragEvent<HTMLDivElement>) => { if (dropAttach.current && e.dataTransfer?.types?.includes?.('Files')) e.preventDefault() },
    onDrop: (e: ReactDragEvent<HTMLDivElement>) => {
      if (!dropAttach.current || !e.dataTransfer?.files?.length) return
      e.preventDefault()
      ;[...e.dataTransfer.files].forEach(f => dropAttach.current?.(f))
    },
  }
  // THE USER'S MESSAGES THE ENGINE HAS NOT STORED YET (DmLocal; Hubchat's outgoing store)
  const [locals, setLocals] = useState<DmLocal[]>([])
  const localsRef = useRef(locals); localsRef.current = locals
  const localSeq = useRef(0)
  const inFlightUnsend = useRef(new Set<string>())
  const unsendBusy = useRef(false)
  const applyRestoredComposer = useCallback((restored: RestoredComposerState) => {
    if (mountedRef.current) {
      setReplyIds(restored.replyIds)
      setUrgent(restored.urgent)
      restoreBox.current?.({
        text: restored.text,
        attached: restored.attached,
        overwrite: true,
        object: restored.object,
        selections: restored.selections,
        notice: restored.notice,
      })
    } else {
      // User switched to another chat while the unsend request was in flight:
      // write the restored draft under the original chat's key so the open chat is never clobbered.
      writeComposerDraft(draftKey, {
        text: restored.text,
        attached: restored.attached,
        object: restored.object,
        selections: restored.selections,
        notice: restored.notice,
      })
      writeDraftList(draftKey, restored.replyIds)
      writeDraftUrgent(draftKey, restored.urgent)
    }
  }, [draftKey])
  const launch = (item: DmLocal) => {
    const p = item.run()
    item.settled = p
    p.then(
      (r) => setLocals(ls => ls.map(l => l.key === item.key ? { ...l, state: 'sent', id: (r && r.id) || undefined } : l)),
      (e: unknown) => {
        const error = e instanceof Error ? e.message : String(e)
        // alpha.1 point 11's toast stays; the message stays too, as its failed bubble
        toast([`error: ${error}`])
        setLocals(ls => ls.map(l => l.key === item.key ? { ...l, state: 'failed', error } : l))
      })
  }
  const retryLocal = (key: string) => {
    const item = localsRef.current.find(l => l.key === key)
    if (!item || item.state !== 'failed') return
    setLocals(ls => ls.map(l => l.key === key ? { ...l, state: 'sending', error: undefined } : l))
    launch(item)
  }
  /** Discard: the bubble goes and its message is back in the box (Hubchat's restore) */
  const discardLocal = (key: string) => {
    const item = localsRef.current.find(l => l.key === key)
    if (!item) return
    setLocals(ls => ls.filter(l => l.key !== key))
    restoreBox.current?.({ text: item.text === '(file attached)' ? '' : item.text, attached: item.attached })
  }
  const unsendServerEntry = async (e: DmEntry, silent: boolean): Promise<boolean> => {
    const target = e.mail ? canUnsendEntry(e, e.mail, chat.kind, peer, nodes) : null
    if (!target || inFlightUnsend.current.has(target.mid)) return false
    inFlightUnsend.current.add(target.mid)
    unsendBusy.current = true
    try {
      const res = await onUnsend(target.nid, target.mid)
      if (res.reopened_ask) {
        unsendSubmittedAsk(slug, res.reopened_ask.id, res.reopened_ask.answer)
      } else {
        applyRestoredComposer(extractUnsentComposerState(e.mail!, slug, res))
      }
      toast([unsendToast(res.missing_attachments)])
      return true
    } catch (err) {
      if (!silent && !isSilentAlreadyReadRefusal(err, (e.mail as MailEntry | undefined)?.read_at)) {
        toast([unsendRefusalText(err)])
      }
      return false
    } finally {
      inFlightUnsend.current.delete(target.mid)
      unsendBusy.current = false
    }
  }
  const unsendLocal = async (item: DmLocal, silent: boolean): Promise<boolean> => {
    if (item.state === 'failed' || inFlightUnsend.current.has(item.key)) return false
    inFlightUnsend.current.add(item.key)
    unsendBusy.current = true
    try {
      let id = item.id
      if (!id && item.settled) {
        try {
          const r = await item.settled
          id = r && typeof r.id === 'string' ? r.id : undefined
        } catch {
          return false
        }
      }
      if (!id) {
        if (!silent) toast(["Couldn't unsend message"])
        return false
      }
      if (mountedRef.current) setLocals(ls => ls.filter(l => l.key !== item.key))
      try {
        const res = await onUnsend(item.recipient, id)
        const missingPaths = new Set(res.missing_paths ?? [])
        const missingNames = new Set(res.missing_attachments ?? [])
        const kept = item.attached.filter(a => !missingPaths.has(a.path)
          && !(missingPaths.size === 0 && missingNames.size > 0 && missingNames.has(a.name)))
        const rawText = res.body != null ? res.body : item.text
        const restoredText = attachmentOnlyBody(rawText, item.attached) ? '' : rawText
        applyRestoredComposer({
          text: restoredText,
          attached: kept,
          replyIds: item.replyIds,
          object: item.object,
          selections: item.selections,
          notice: item.notice,
          urgent: item.urgent,
        })
        toast([unsendToast(res.missing_attachments)])
        return true
      } catch (err) {
        if (mountedRef.current) {
          setLocals(ls => ls.some(l => l.key === item.key) ? ls : [...ls, { ...item, state: 'sent', id }])
        }
        if (!silent && !isSilentAlreadyReadRefusal(err)) {
          toast([unsendRefusalText(err)])
        }
        return false
      }
    } finally {
      inFlightUnsend.current.delete(item.key)
      unsendBusy.current = false
    }
  }
  const unsendLast = (): boolean => {
    if (replyIds.length > 0) return false
    if (unsendBusy.current) return true
    const peerLocals = localsRef.current.filter(l => l.peer === peer)
    if (peerLocals.length > 0) {
      const newestLocal = peerLocals[peerLocals.length - 1]!
      if (newestLocal.state === 'failed') {
        toast(['Message was not sent'])
        return true
      }
      void unsendLocal(newestLocal, false)
      return true
    }
    for (let i = all.length - 1; i >= 0; i--) {
      const e = all[i]!
      if (!e.out || !e.mail) continue
      if (canUnsendEntry(e, e.mail, chat.kind, peer, nodes)) {
        void unsendServerEntry(e, false)
        return true
      }
      // Never reach past a read/delivered or non-unsendable newest own message.
      // Show the refusal notice unless it is already_read from >60s ago, while still
      // returning true so Ctrl+Z is consumed and never falls through to org history undo.
      const refusal = unsendRefusalOutcomeForEntry(e, e.mail, chat.kind, peer, nodes)
      if (refusal) {
        if (!refusal.silent) toast([refusal.text])
        return true
      }
      return false
    }
    return false
  }
  const canWrite = chat.live && (chat.kind === 'agent' || chat.kind === 'project')
  const unsendLastRef = useRef(unsendLast)
  unsendLastRef.current = unsendLast
  // Panel-level Ctrl/Cmd+Z: works even when focus moved out of the composer textarea
  // (e.g. onto the timeline or document.body right after a right-click menu click),
  // while leaving text undo in non-empty boxes, other inputs, and overlaid modals untouched.
  useEffect(() => {
    if (!canWrite) return
    const doc = scroller.current?.ownerDocument ?? document
    const handleKeyDown = (e: KeyboardEvent): boolean => {
      if (e.defaultPrevented || e.shiftKey || e.altKey || e.repeat || e.isComposing) return false
      const undoMod = isMacPlatform(doc.defaultView?.navigator) ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey
      if (!undoMod || e.key.toLowerCase() !== 'z') return false
      const target = e.target as HTMLElement | null
      if (target && (target.tagName === 'INPUT' || target.tagName === 'TEXTAREA' || target.tagName === 'SELECT'
        || target.isContentEditable || Boolean(target.closest?.('[contenteditable="true"]')))) {
        return false
      }
      const panel = scroller.current?.closest('.dm-panel') ?? null
      const inPanel = Boolean(panel && target && panel.contains(target))
      const onBody = !target || target === doc.body || target === doc.documentElement
      if (!inPanel) {
        // When Chats is pinned beside the canvas, body-focused Ctrl+Z belongs to org history, not Chats.
        if (!onBody || !panel || panel.classList.contains('modalpin-win')) return false
      }
      if (hasOpenMenuOrDialog(doc, panel)) return false
      if (!composerEmpty.current?.()) return false
      if (unsendLastRef.current()) {
        e.preventDefault()
        e.stopPropagation()
        return true
      }
      return false
    }
    const unregister = registerLocalUndo(doc, (e) => handleKeyDown(e))
    const onKeyDown = (e: KeyboardEvent) => { handleKeyDown(e) }
    doc.addEventListener('keydown', onKeyDown)
    return () => {
      unregister()
      doc.removeEventListener('keydown', onKeyDown)
    }
  }, [canWrite, peer])
  // the engine's row has arrived: it replaces the local bubble (never both)
  useEffect(() => {
    const sameText = (l: DmLocal) => all.filter(e => e.out && e.mail?.body === l.text).length
    const done = locals.filter(l => l.state === 'sent' && (sameText(l) > l.same
      || (!!l.id && all.some(e => e.key === l.id || e.mail?.id === l.id || e.copies?.includes(l.id!)))))
    if (done.length) setLocals(ls => ls.filter(l => !done.includes(l)))
  }, [all, locals])

  const send = (text: string, attachments?: string[], notice?: boolean, cast?: boolean,
    objectTarget?: ReplyTarget, selections?: SelectionTarget[], attachedFull?: { name: string; path: string; bytes: number }[],
    draftMeta?: { object: ComposerObject | null; selections: SelectionDraft[] }) => {
    const targets = replies
    const sentReplyIds = targets.map(t => t.id).filter((id): id is string => !!id)
    // sending goes to the newest message and stays there while the sent message and its answers come in, unless
    // the reader moves away meanwhile: the receipt below follows only if they did nothing since
    toBottom()
    const sendRev = feedRev()
    const urgency = chat.node?.dnd ? urgent : undefined
    if (urgent) setUrgent(undefined)
    const mailTarget = (m: MailRow) => ({ kind: 'mail' as const, org: slug, box: 'user' as const, id: m.id })
    // WHO A REPLY IN A PROJECT'S CHAT GOES TO: the member whose bubble it
    // answers, directly; or the project, when it follows up on the user's own
    // message there (the engine then hands it to that job's holder).
    let recipient = peer
    if (chat.kind === 'project' && targets.length && !cast) {
      const members = [...new Set(targets.filter(t => t.from !== USER).map(t => t.from))]
      if (members.length > 1 || (members.length === 1 && targets.some(t => t.from === USER))) {
        const mixed = new Error('In a project chat, reply to one agent at a time, or follow up on your own message.')
        setReplyError(mixed.message)
        return Promise.reject(mixed)
      }
      if (members.length === 1) recipient = members[0]!
    }
    /** INSTANT SEND (USER 2026-11-25 m1454b39b8fd0): the message is a bubble now; the engine's
     *  answer settles it, and a refusal leaves it with Retry and Discard instead of a toast */
    const dispatch = (run: () => Promise<{ id?: string } | void>) => {
      const item: DmLocal = { key: `local-${peer}-${++localSeq.current}`, peer, recipient, text,
        attached: attachedFull ?? (attachments ?? []).map(p => ({ name: p.split('/').pop() ?? p, path: p, bytes: 0 })),
        replyIds: sentReplyIds, object: draftMeta?.object ?? null, selections: draftMeta?.selections ?? [],
        notice: Boolean(notice), urgent: urgency,
        at: new Date().toISOString(), state: 'sending', run, same: all.filter(e => e.out && e.mail?.body === text).length }
      setLocals(ls => [...ls, item])
      launch(item)
      return Promise.resolve()
    }
    const sent = (receipt: { id?: string; warnings?: string[] }) => {
      if (receipt.warnings?.length) toast(receipt.warnings)
      followFeed(sendRev)
      onChanged()
    }
    // WRITING TO A CHAT THAT IS A REQUEST APPROVES IT (USER 2026-11-23
    // mae2b1aa37a9b: "or just replied inline to auto-approve"): the existing
    // grant first, so the request is answered as a request. A grant the
    // engine refuses does not hold the message back: the message is still
    // the user's to send, and the request stays in the chat to answer.
    const approved = chat.request ? onApprove().catch(() => undefined) : Promise.resolve()
    if (cast && project) {
      // THE MEGAPHONE: one copy to every agent under the project, by the desk's
      // own route and with its line; what the message answers goes with it,
      // and the engine resolves that for each recipient
      const castTargets = [...(objectTarget ? [objectTarget] : []), ...targets.map(mailTarget), ...(selections ?? [])]
      return approved.then(() => broadcastMessage(slug, peer, text, attachments, notice, castDnd.length ? urgent : undefined,
        castTargets.length ? castTargets : undefined)).then((r) => {
        toast([`sent to ${r.sent.length} of ${r.sent.length + r.refused.length} agents under ${peer}` + (notice ? ' as a notice' : ''),
          ...r.refused.map((f) => `${f.to}: ${f.why}`)])
        if (!r.sent.length) throw new Error(r.refused.map((f) => f.why).join('; ') || 'broadcast was not accepted')
        setReplyIds([])
        followFeed(sendRev)
        onChanged()
      })
    }
    if (!targets.length && !objectTarget && !selections?.length) {
      // A NEW MESSAGE TYPED IN THIS PANEL, not a reply: it says so to the agent
      // (USER 2026-11-23 m79c022311f95, m034b5c83b8f2), which then answers by
      // mail to the user, the only thing this panel shows.
      return dispatch(() => approved.then(() => sendPanelMessage(slug, peer, text, attachments, notice, urgency))
        .then((receipt) => { sent(receipt); return { id: receipt.id } }))
    }
    // a reply: the classic mailbox's own call and target shapes
    const target = selections?.length
      ? [...(objectTarget ? [objectTarget] : []), ...targets.map(mailTarget), ...selections]
      : objectTarget ?? (targets.length > 1 ? targets.map(mailTarget) : mailTarget(targets[0]!))
    // the reply targets leave the box with the message, as the text does
    setReplyIds([])
    return dispatch(() => approved.then(() => sendLinkedReply(slug, recipient, text, target, attachments, notice, urgency))
      .then(async (receipt) => {
        sent(receipt)
        // commands have no mail receipt; read the originals only after a durable reply
        const answered = targets.filter(t => t.from !== USER)
        if (receipt.id && answered.length) {
          try { await readNow(answered as MailEntry[]) }
          catch { toast(['Reply sent, but could not mark the original mail read.']) }
        }
        return { id: receipt.id }
      }))
  }

  const fileHref = (path: string, m: MailRow) => {
    const owner = m.to != null ? m.to : m.from
    return typeof owner === 'string' && owner ? fileUrl(slug, owner, path) : ''
  }
  const mdBase = (m: MailRow) => {
    const owner = m.to != null ? m.to : m.from
    return typeof owner === 'string' && owner ? fileBase(slug, owner) : ''
  }
  const senderChip = (id: string) => <SenderChip id={id} nodes={nodes} onFocusAgent={onFocusAgent} />

  const canReplyTo = (e: DmEntry, m: MailRow): boolean =>
    !!m.id && chat.live && (!e.out || chat.kind === 'agent' || (chat.kind === 'project' && !!e.job))
  /** THE MESSAGE'S OTHER PLACES (USER 2026-11-28, docket mail-link-context-menus-open-in-recipient-s-inbo; the shared
   *  builder canvas/mailboxviews.ts): the agent's inbox or outbox and the user's ("View in @agent's inbox", USER
   *  2026-11-24 m107404c86d5a; "View in your inbox"/"your outbox" take the place of "View in classic inbox", USER
   *  2026-11-25 ma79665bf7f2e, through the same classic jump), and the agent's transcript (USER 2026-11-24
   *  m3c9cf622c450, m3a9dde56818f "but only if they've been delivered and unqueued", 2026-11-28 mab64f2c27c76 "View
   *  in @sender's transcript"): the agent's own mail always has one, the user's once its CLI has taken it (the check
   *  mark). This chat is where it is shown, so no View in chat. */
  const viewsOf = (e: DmEntry, m: MailRow): MenuItem[] => {
    if (!m.id) return []
    const id = m.id
    const agent = e.via ?? (chat.kind === 'agent' || chat.kind === 'project' ? peer : '')
    const row = e.out ? { from: '@user', to: (m as { to?: string }).to ?? (agent || undefined), delivered: (m as MailEntry).delivered === true }
      : { from: e.via ?? m.from }
    return mailboxViewEntries({ row: { ...row, id }, holder: { box: 'user' }, here: { chat: peer },
      view: (side, mid) => {
        if (side.box === 'user') { onViewClassic?.(mid); return }
        const target = resolveRef({ kind: 'mail', org: slug, box: side.box, node: side.node, id: mid }, refs.world)
        // the mailbox itself, not the chat the mail-link router would choose while the chats are on (mailboxpref askForMailbox)
        if (target.outcome === 'ready') { askForMailbox(mid); refs.onOpen(target) }
      },
      // a retired agent's mailbox does not open and it has no transcript
      mailbox: { has: name => !!nodes.get(name) },
      transcript: onFocusAgent ? { has: name => !!nodes.get(name) && nodes.get(name)!.kind !== 'project',
        open: (name, mid) => { requestTranscriptMail(slug, name, mid, m.at ?? undefined); onFocusAgent(name) } } : undefined })
      // the user's own box only where the panel has its classic jump
      .filter(v => onViewClassic || (v.label !== VIEW_WORDS.userInbox && v.label !== VIEW_WORDS.userOutbox))
  }
  /** Unsend for the user's own undelivered mail (own agents, waiting project jobs,
   *  and pure-question ask answers; Hubchat 1.7.0 cb019ed UX symmetry). */
  const unsendOf = (e: DmEntry, m: MailRow): (() => void) | undefined =>
    canUnsendEntry(e, m, chat.kind, peer, nodes) ? () => { void unsendServerEntry(e, false) } : undefined
  /** what an entry forwards as (forwardmail.ts): never a message whose files are still on their way */
  const forwardOf = (e: DmEntry): ForwardTarget | null => forwardTargetOf(e, { moving: !!(e.mail?.id && transfers.get(e.mail.id)) })
  const forwardItem = (e: DmEntry): DmForwardItem | null => {
    const target = forwardOf(e)
    if (!target) return null
    return { target, at: e.at, who: e.out ? 'You' : e.via ?? e.ask?.node ?? (chat.kind === 'system' ? 'System' : e.mail?.from ?? name),
      brief: e.ask ? askBrief(e.ask) : e.mail ? mailBrief(e.mail) : '', files: e.mail ? (e.mail.attachments ?? []).length : 0 }
  }
  /** Forward the entries with these keys, in the order they stand in the chat whatever order they were picked in. */
  const forward = (keys: readonly string[], done: () => void = () => {}) => {
    if (!onForward) return
    const items = all.filter(e => keys.includes(e.key)).map(forwardItem).filter((i): i is DmForwardItem => !!i)
    if (!items.length) return
    if (items.length > FORWARD_MAX_MESSAGES) { toast([`A forward holds at most ${FORWARD_MAX_MESSAGES} messages; ${items.length} are selected.`]); return }
    onForward(items, done)
  }
  // a selected message that has gone (deleted, taken back) is not counted
  const pickedEntries = all.filter(e => picked.includes(e.key))
  const repliable = pickedEntries.filter(e => e.mail && canReplyTo(e, e.mail))
  const replySel = () => {
    if (!repliable.length) return
    for (const e of repliable) addReply(e.mail!)
    setPicked([])
  }
  const rows: ReactNode[] = []
  let day = ''
  let prev: DmEntry | null = null
  for (const e of entries) {
    const d = dayKey(e.at)
    if (d !== day) { rows.push(<div className="dm-day" key={'day' + d}><span>{dayLabel(e.at)}</span></div>); day = d; prev = null }
    if (newFrom && e.key === newFrom) {
      const n = all.filter(x => !x.out && x.mail && x.at >= e.at).length
      rows.push(<div className="dm-newmark" key="new">{n} new message{n === 1 ? '' : 's'}</div>)
    }
    const first = !prev || prev.out !== e.out || !!e.ask || !!prev.ask
      || Date.parse(e.at) - Date.parse(prev.at) > GROUP_GAP_MS
    if (e.ask) {
      const askAns = !askIsOpen(e.ask) && e.ask.kind === 'question'
        ? findUnsendableAskAnswer(String(e.ask.id), (e.ask as { answer_mail?: string }).answer_mail, all, chat.kind, peer, nodes)
        : null
      rows.push(<DmAsk key={e.key} entry={e} slug={slug} tree={tree} node={nodes.get(e.ask.node)}
        toast={toast} refs={refs} flash={flash?.key === e.key ? flash.seq : null}
        selected={picked.includes(e.key)} onSelect={forwardOf(e) ? () => toggleSel(e.key) : undefined}
        onForward={onForward && forwardOf(e) ? () => forward([e.key]) : undefined}
        onUnsend={askAns ? () => { void unsendServerEntry(askAns, false) } : undefined} />)
    } else if (e.mail) {
      const m = e.mail
      rows.push(<DmBubble key={e.key} entry={e} m={m} first={first} slug={slug} refs={refs} toast={toast}
        flash={flash?.key === e.key ? flash.seq : null}
        replying={replyIds.includes(e.key)} system={chat.kind === 'system'}
        sender={senderChip} fileHref={fileHref} mdBase={mdBase} locateMail={locateMail} describeMail={describeMail}
        views={viewsOf(e, m)} transfer={m.id ? transfers.get(m.id) : undefined}
        /* the user's own message can be answered too (USER 2026-11-24 mf2cbc358ad35 "need to be able to
           reply to myself"): in an agent's chat the reply goes to that agent with the user's earlier mail
           as its target; in a project's chat it follows up on that job */
        onReply={canReplyTo(e, m) ? () => addReply(m) : undefined} highlighted={hl === e.key}
        /* a sketch on a picture from a message answers that message, as Hubchat's does */
        onSketch={chat.live && (chat.kind === 'agent' || chat.kind === 'project')
          ? (url, name) => sketchOpen.current?.(url, name, canReplyTo(e, m) ? () => addReply(m) : undefined) : undefined}
        selected={picked.includes(e.key)} onSelect={forwardOf(e) ? () => toggleSel(e.key) : undefined}
        onForward={onForward && forwardOf(e) ? () => forward([e.key]) : undefined}
        onRead={e.unread ? () => { readNow([m as MailEntry]).catch((err: Error) => toast([`could not mark read: ${err.message}`])) } : undefined}
        onDelete={!e.out && m.id ? () => onDelete(m as MailEntry) : undefined}
        onUnsend={unsendOf(e, m)}
        reactions={reactionsOf ? reactionsOf(m) : m.reactions}
        onReact={onReact ? (emoji, mine) => onReact(m, emoji, mine) : undefined}
        onAckJob={!e.out ? (reply, opts) => acknowledgeJob({
          row: m as MailEntry, reply, attachments: opts?.attachments, notice: opts?.notice,
          sendReply: (row, replyText, o) => sendLinkedReply(slug, row.from, replyText,
            opts?.objectTarget ?? { kind: 'mail', org: slug, box: 'user', id: row.id! }, o?.attachments, o?.notice),
          ack: (copy, replyId) => runOp(slug, { op: 'user_job_ack', copy, ...(replyId ? { reply: replyId } : {}) }),
        }).then(() => { toast(['job acknowledged']); onChanged() })
          .catch((err: Error) => { toast([`error: ${err.message}`]); throw err }) : undefined} />)
    }
    prev = e
  }
  // the user's messages the engine has not stored yet, newest last (DmLocal)
  for (const l of locals) {
    if (l.peer !== peer) continue
    const m = { id: l.key, from: USER, to: peer, at: l.at, kind: 'message', body: l.text,
      attachments: l.attached.map(a => ({ path: a.path, name: a.name, bytes: a.bytes })) } as unknown as MailRow
    const e: DmEntry = { key: l.key, at: l.at, out: true, unread: false, mail: m }
    const first = !prev || !prev.out || !!prev.ask || Date.parse(e.at) - Date.parse(prev.at) > GROUP_GAP_MS
    rows.push(<DmBubble key={l.key} entry={e} m={m} first={first} slug={slug} refs={refs} toast={toast}
      flash={null} replying={false} sender={senderChip} fileHref={fileHref} mdBase={mdBase} locateMail={locateMail} describeMail={describeMail}
      onUnsend={l.state !== 'failed' ? () => { void unsendLocal(l, false) } : undefined}
      local={{ state: l.state, error: l.error, retry: () => retryLocal(l.key), discard: () => discardLocal(l.key) }} />)
    prev = e
  }
  // the request itself, last: it is what waits on the user in this chat
  if (chat.request) {
    rows.push(<DmAudienceRequest key="audience-request" peer={peer} name={name} request={chat.request}
      canWrite={chat.live} onApprove={() => { onApprove().catch((e: Error) => toast([`error: ${e.message}`])) }}
      onDeny={onClose} />)
  }

  const agent = chat.kind === 'agent' && chat.live ? chat.node as CanvasNode | null : null
  return (
    <>
      {/* THE HEADER'S MENU, Hubchat's (USER 2026-11-25 m1454b39b8fd0): Mark read when unread, then
          the chat's mention; a press on the name link keeps that link's own menu */}
      <div className="dm-head" data-dm-peer={peer}
        onContextMenu={chat.kind === 'system' && chat.unread <= 0 ? undefined : (e: ReactMouseEvent<HTMLDivElement>) => {
          const anchor = e.currentTarget
          headMenu.open(e, () => [
            ...(chat.unread > 0 ? [{ label: 'Mark read', onSelect: onMarkRead }] : []),
            ...(chat.kind !== 'system' ? [agentCopyEntry(anchor, peer, toast)] : []),
          ])
        }}>
        <DmAvatar chat={chat} />
        <div className="dm-who">
          <div className="dm-who-l1">
            {/* the agent link every reference to an agent is (`NodeLink`: its
                chip, tooltip, menu and click), USER 2026-11-23 mae2b1aa37a9b */}
            {chat.node
              ? <span className="dm-who-name"><NodeLink id={peer} tier={nodeTierOf(chat.node as CanvasNode)}
                  /* the picture beside it is the model's chip already: shown once (USER 2026-11-24 m20d439cd7dce) */
                  chip={false}
                  onFocus={onFocusAgent ? (id) => onFocusAgent(id) : undefined} /></span>
              : isHubAddress(peer) ? <HubContactChip address={peer} /> : <span className="dm-who-name"><span className="cc-name">{name}</span></span>}
            <DmStanding chat={chat} onFocusAgent={onFocusAgent} />
          </div>
          <div className="dm-who-l2">
            {chat.node && chat.kind === 'agent'
              ? <TrayStatus node={chat.node as CanvasNode} turn={chat.node.turns?.[chat.node.turns.length - 1]} live={chat.live} />
              : <span className="dim">{chat.kind === 'project' ? 'project' : chat.kind === 'system' ? 'notices and decisions' : 'not in this organization now'}</span>}
          </div>
        </div>
        {chat.node && <button type="button" className="iconbtn dm-gear"
          title={`${name}'s settings`} aria-label={`Open ${name}'s settings`}
          onClick={() => onAgentSettings(peer)}><SettingsIcon fontSize="inherit" /></button>}
        <button type="button" className="iconbtn dm-close" disabled={!rule.can} aria-disabled={!rule.can}
          title={rule.title} aria-label={rule.can ? `Close the chat with ${name}` : `The chat with ${name} cannot be closed`}
          {...closeHoverProps(onCloseHover)}
          onClick={onClose}><CloseIcon fontSize="inherit" /></button>
      </div>
      {headMenu.node}
      <div className="dm-timeline-wrap" {...dropProps}>
      <div className="dm-timeline" ref={setScroller} role="log" aria-label={`Messages with ${name}`}
        data-dm-drawn={entries.length} data-dm-loaded={all.length}
        /* the keyboard walk (above): focusable for it, never a Tab stop of its own */
        tabIndex={-1} onKeyDown={walkKeys} onMouseDown={() => { if (hlRef.current) leaveHl() }}
        onBlur={(e) => { if (hlRef.current && e.currentTarget.ownerDocument.hasFocus() && !e.currentTarget.contains(e.relatedTarget as Node | null)) leaveHl() }}
        onWheel={(e) => { if (e.deltaY < 0 && (scroller.current?.scrollTop ?? 1) <= 0) older(true) }}>
        {/* where a mail link in it is shown: this chat (canvas/mailboxviews.ts mailPlaceAt) */}
        <div className="dm-timeline-inner" data-mail-place={`chat:${peer}`} ref={bindContent}>
          {/* no button: older messages load as the top comes near (`older`) */}
          {loadingOlder && fills && <div className="dm-older" role="status">loading older messages…</div>}
          {historyError && <div role="alert" className="dm-history-error">Could not load older mail. <button onClick={onRetryHistory}>Retry</button></div>}
          {!all.length && <div className="dm-start">
            <DmAvatar chat={chat} />
            <b {...dmNameField(peer)}>{name}</b>
            <span className="dim">{canWrite ? 'No messages yet. What you write here reaches it as mail from you.'
              : 'No messages here.'}</span>
          </div>}
          {rows}
          {/* Hubchat's typing row: its name and three dots, announced politely */}
          {writing && <div className="dm-typing-row" role="status" aria-live="polite" data-dm-typing={peer}>
            <DmTypingDots /><span>{name} is typing…</span>
          </div>}
        </div>
      </div>
      {feed.showJump && <button type="button" className="dm-jump" onClick={toBottom} title="Jump to the newest message"
        aria-label={'Jump to the newest message' + (feed.newBelow ? `, ${feed.newBelow > 99 ? '99+' : feed.newBelow} new` : '')}><ArrowDownIcon fontSize="inherit" />
        {feed.newBelow > 0 && <span className="dm-badge" aria-hidden="true">{feed.newBelow > 99 ? '99+' : feed.newBelow}</span>}</button>}
      </div>
      {/* Hubchat's selection bar (its Conversation.tsx `.selbar`): how many, how to change it, what to do with them */}
      {pickedEntries.length > 0 && <div className="dm-selbar" role="toolbar" aria-label="Selected messages">
        <span className="dm-selbar-n">{pickedEntries.length} selected</span>
        <span className="dm-selbar-hint">Ctrl+click adds or removes a message</span>
        {repliable.length > 0 && <button type="button" className="dm-selbar-act" onClick={replySel}><ReplyIcon fontSize="inherit" /> Reply</button>}
        {onForward && <button type="button" className="dm-selbar-act" onClick={() => forward(picked, () => setPicked([]))}><ForwardIcon fontSize="inherit" /> Forward</button>}
        <button type="button" className="iconbtn dm-selbar-clear" title="Clear selection (Esc)" aria-label="Clear selection"
          onClick={() => setPicked([])}><CloseIcon fontSize="inherit" /></button>
      </div>}
      <span className="dm-sr dm-walk-said" role="status" aria-live="polite">{walkSaid}</span>
      {/* Orgtree's own chat has no message box and no line in its place (USER 2026-11-26 m5ade5cb71f04
          "remove this"): its messages run to the bottom */}
      {chat.kind !== 'system' && <div className="dm-compose" ref={boxRef} onKeyDown={boxKeys} {...dropProps}>
        {replies.length > 0 && <div className="dm-replybar" role="group" aria-label="Replying to">
          <ReplyIcon fontSize="inherit" />
          <div className="dm-replybar-list">
            {replies.map(m => <div className="dm-replybar-row" key={m.id}>
              <span className="dm-replybar-text">{mailBrief(m) || 'a message'}</span>
              <button type="button" className="chip-x" title="Do not reply to this message" aria-label="Do not reply to this message"
                onClick={() => setReplyIds(ids => ids.filter(id => id !== m.id))}><CloseIcon fontSize="inherit" /></button>
            </div>)}
          </div>
          {replies.length > 1 && <button type="button" className="dm-replybar-clear" onClick={() => setReplyIds([])}>Cancel all</button>}
        </div>}
        {replyError && <div role="alert" className="mail-reply-state failed">{replyError}</div>}
        {unheard && <InboxNoListeners project={peer} />}
        {canWrite
          ? <MailReplyBox key={peer} target={peer} slug={slug} toast={toast} objectActions broadcast={broadcast}
              canObjectReply={chat.kind === 'project' ? (t) => t.kind !== 'document' || projectPresentationRecipient(t) !== null : undefined}
              onObjectReply={chat.kind === 'project' && onOpenPresentationReply ? (t) => {
                if (t.kind !== 'document') return false
                const recipient = projectPresentationRecipient(t)
                if (!recipient) return true
                onOpenPresentationReply(recipient, { ...t, sender: recipient })
                return true
              } : undefined}
              stageObjectRef={stageObjectBox}
              draftKey={draftKey} quietSent escapeRemovesFile transcriptTexts={chatTexts} attachRef={dropAttach} restoreRef={restoreBox}
              emptyRef={composerEmpty} sketch={sketchOpen} onUnsendLast={unsendLast}
              /* Up and Down walk what was sent to this agent: its desk's own history */
              history={chat.kind === 'agent' ? { slug, id: peer } : undefined}
              placeholder={!replies.length ? `message ${peer}…`
                : chat.kind !== 'project' ? `reply to ${peer}…`
                : replies[0]!.from === USER ? `follow up on your message to ${peer}…` : `reply to ${replies[0]!.from}…`}
              sendLabel={replies.length ? 'reply' : 'send'} onSend={send}
              /* THE DESK'S MESSAGE BOX (USER 2026-11-24 m15c78be3a1db): its
                 layout and classes (MailReplyBox `desk`), and for an agent its
                 own controls with the desk's saves: the urgent option and fast
                 mode over effort and send (USER 2026-11-23 mae2b1aa37a9b) */
              desk={{
                armed: (agent?.dnd || (megaphone && castDnd.length > 0)) && urgent ? 'urgent-armed' : '',
                fast: agent ? <>
                  <UrgentAgentOptions active={agent.dnd} value={urgent} onChange={setUrgent} />
                  <FastModeButton node={agent} slug={slug} toast={toast} />
                </> : project ? <UrgentAgentOptions active={megaphone && castDnd.length > 0} value={urgent} onChange={setUrgent} /> : undefined,
                primary: agent ? <AgentEffortButton node={agent} slug={slug} toast={toast} /> : undefined,
              }} />
          : <div className="dm-nowrite dim">{chat.node ? `${peer} is retired and cannot be written to.` : `${name} cannot be written to from here.`}</div>}
      </div>}
    </>
  )
}

/** A MESSAGE THE USER JUST SENT, before the engine's row for it (Hubchat's local outgoing message,
 *  USER 2026-11-25 m1454b39b8fd0): drawn at once with the clock; a refused one stays with "Not
 *  sent", Retry and Discard; once the engine has it, its own row replaces this one. */
/** Where a Ctrl+click belongs to what is under it, not to the message's selection. */
const SELECT_SKIP = 'button, a, input, textarea, select, video, audio, .attach-row, .reply-preview, [contenteditable="true"]'

interface DmLocal {
  key: string
  peer: string
  /** actual node id that received the send (e.g. a member in a project thread) */
  recipient: string
  text: string
  attached: { name: string; path: string; bytes: number }[]
  replyIds: string[]
  object: ComposerObject | null
  selections: SelectionDraft[]
  notice: boolean
  urgent?: UrgentAgentMail
  at: string
  state: 'sending' | 'failed' | 'sent'
  error?: string
  /** the engine's id for it, once taken: its row replaces this bubble when it arrives */
  id?: string
  /** resolves when the in-flight send settles (used by immediate Unsend / Ctrl+Z) */
  settled?: Promise<{ id?: string } | void>
  /** how many of the user's rows in this chat had this text when it was sent: one more, and it has arrived
   *  (an engine whose receipt names no id, or another one, still replaces it, never doubles it) */
  same: number
  run: () => Promise<{ id?: string } | void>
}

function DmBubble({ entry, m, first, slug, refs, toast, flash, replying, system, sender, fileHref, mdBase,
  locateMail, describeMail, views, onReply, onRead, onDelete, onUnsend, onAckJob, highlighted, local, transfer, selected, onSelect, onForward,
  onSketch, reactions, onReact }: {
  entry: DmEntry; m: MailRow; first: boolean; slug: string; refs: RefRoutes; toast: ToastFn
  /** it is one of the selected messages (the conversation's selection bar) */
  selected?: boolean
  /** add it to, or take it out of, the selection; absent on a message that cannot be forwarded */
  onSelect?: () => void
  /** forward this one message to other chats */
  onForward?: () => void
  /** the transfer carrying this message's files, while it is unfinished */
  transfer?: MailTransfer
  /** the user's own message the engine has not stored yet (DmLocal): its state and its two answers */
  local?: { state: 'sending' | 'failed' | 'sent'; error?: string; retry: () => void; discard: () => void }
  locateMail: LocateMail
  describeMail?: (id: string) => string
  /** the message's other places (viewsOf, the shared builder canvas/mailboxviews.ts) */
  views?: MenuItem[]
  /** the keyboard walk stands on this message */
  highlighted?: boolean
  /** a message the system sent: tagged S (USER 2026-11-23 mf47548121ae5) */
  system?: boolean
  flash: number | null
  replying: boolean
  sender: (id: string, m: MailRow) => ReactNode
  fileHref: (path: string, m: MailRow) => string
  mdBase: (m: MailRow) => string
  onReply?: () => void
  onRead?: () => void
  onDelete?: () => void
  /** unsend this unread/waiting message (Hubchat 1.7.0 cb019ed UX symmetry); absent once picked up */
  onUnsend?: () => void
  onAckJob?: (reply?: string, opts?: { attachments?: string[]; notice?: boolean; objectTarget?: ReplyTarget }) => Promise<unknown>
  /** a picture in this bubble opens the sketch sheet of the chat's message box (url, name) */
  onSketch?: (url: string, name: string) => void
  reactions?: readonly MailReaction[]
  onReact?: (emoji: string, currentlyMine: boolean) => void
}) {
  const menu = useContextMenu(toast)
  const ref = useRef<HTMLDivElement>(null)
  const [pickerAnchor, setPickerAnchor] = useState<HTMLElement | null>(null)
  const [fullPicker, setFullPicker] = useState<{ rect: AnchorRect; doc: Document } | null>(null)
  const effectiveReactions = reactions ?? m.reactions
  const canReact = Boolean(onReact && canUserReactToMail(m, { local: Boolean(local), system }))
  const decoded = decodeEventRow(m, PROFILE)
  const view = decoded.kind === 'known' ? projectEvent(decoded.event, m.from) : null
  // a typed mail that is more than a message draws its whole card, title
  // included; a message, a notice and a reply are their text, and so is a
  // question, with its tag above (USER 2026-11-26 mb2a0028c1a6d "Bubble + tag":
  // with or without a reply target, never the framed "Question · <agent>" card); a request and a decision
  // likewise, with their REQUEST / DECISION tag (USER 2026-11-26 mb633b840c662 "Yes, same (rec.)"); and the user's
  // presentation and ticket replies, with theirs: the quote names what they answer, so no card repeats it (USER 2026-11-27
  // macaf4dfd8733, m49bccaba0b87; its body part drops the docket card's Role / Assigned to rows)
  const variant = view?.event.variant ?? ''
  const ordinary = !view || ['ordinary.message', 'ordinary.notice', 'ordinary.question', 'ordinary.request', 'ordinary.decision',
    'reply.mail', 'reply.document', 'reply.docket'].includes(variant)
  const notice = isMailNotice(m)
  const reply = REPLY_LABEL[variant] ?? null
  const label = KIND_LABEL[m.kind] ?? reply
  // the messages this mail forwards are its cards (MailMessageBody); the bubble says what it is
  const forwarded = mailForward(m)
  const mega = entry.megaphone
  const megaLabel = !mega ? null
    : mega.record ? `Megaphone · ${mega.to} agent${mega.to === 1 ? '' : 's'}` : `Megaphone · ${mega.project}`
  const megaTitle = !mega ? undefined
    : mega.record ? `Sent by megaphone to the agents under ${mega.project}: ${mega.names.join(', ')}. Each has its copy in its own chat.`
      : `One copy of a megaphone send to the ${mega.to} agent${mega.to === 1 ? '' : 's'} under project ${mega.project}`
  // where the user's message to a project stands in its queue
  const job = entry.job
  const holder = job?.holders[job.holders.length - 1]
  const jobTitle = job && job.holders.length > 1 ? `handed to ${job.holders.join(', then ')}` : undefined
  const queued = !entry.out ? m.queue?.job : undefined
  // the user's own mail to an agent: has its CLI taken it? (a project's job says its own state below,
  // and a megaphone's record is not one mail)
  const receipt = entry.out && !job && !mega?.record ? dmReceipt(m as MailEntry, entry.via ?? (m as { to?: string }).to ?? 'the agent') : null
  const reference = !entry.out && m.id ? refToken({ kind: 'mail', org: slug, box: 'user', id: m.id }) : null
  const copy = () => {
    const text = mailRowCopyText(m as CopyableMailRow, PROFILE)
    if (!text.trim()) { toast(['could not copy — message is empty']); return }
    void copyToClipboard(ref.current, text).then(ok => toast([ok ? 'copied the message text' : 'could not copy the message text — clipboard unavailable']))
  }
  // "Sender…": the full menu of the agent that wrote this bubble, the one its links and its card
  // raise, from the shared builder (USER 2026-11-24 mf4eca11dd115, m9316847d3a8a; coordinator
  // m4fff6a32161d). Read when the menu opens; none on the user's own bubble or the system's.
  const registry = useAgentNavRegistry()
  const entries = (anchor: Element): MenuEntry[] => {
    const author = entry.out || system ? '' : entry.via ?? m.from
    const nav = author && !author.startsWith('@') ? registry?.current?.(author, anchor) ?? [] : []
    const senderEntry = nav.length ? nodeMenuAction('Sender…', anchor, author, nav, toast) : undefined
    const base = mailMenuEntries({
    leading: local?.state === 'failed' ? [{ label: 'Retry', onSelect: local.retry }, { label: 'Discard', onSelect: local.discard }] : [
      ...(onReply ? [{ label: 'Reply', onSelect: onReply }] : []),
      ...(onForward ? [{ label: 'Forward…', onSelect: onForward }] : []),
      ...(onSelect ? [{ label: selected ? 'Unselect' : 'Select', onSelect }] : []),
      ...(onRead ? [{ label: 'Mark as read', onSelect: onRead }] : []),
      ...(onDelete ? [{ label: 'Delete', onSelect: onDelete }] : []),
      ...(views ?? []),
      ...(senderEntry ? [senderEntry] : []),
    ],
    copy, canCopy: mailRowCopyText(m as CopyableMailRow, PROFILE).trim() !== '', reference,
    copyReference: () => { if (reference) void copyToClipboard(ref.current, reference).then(ok => toast([ok ? `copied the reference ${reference}` : 'could not copy the reference — clipboard unavailable'])) },
    // Hubchat 1.7.0 (cb019ed MessageView.tsx): danger item with UndoIcon at bottom after separator
    trailing: onUnsend ? [{ label: UNSEND_LABEL, icon: <UndoIcon fontSize="inherit" />, danger: true, onSelect: onUnsend }] : undefined,
  })
    return canReact && onReact
      ? [quickReactionStrip(effectiveReactions, onReact, (rect, doc) => setFullPicker({ rect, doc })), 'sep' as const, ...base]
      : base
  }
  return (
    <div ref={ref} data-dm-entry={entry.key} data-dm-via={entry.via}
      className={'dm-msg ' + (entry.out ? 'out' : 'in') + (first ? ' first' : '') + (entry.unread ? ' unread' : '')
        + (flash != null ? ' flash' : '') + (replying ? ' replying' : '') + (highlighted ? ' hl' : '') + (selected ? ' sel' : '')
        + (local ? ' local' + (local.state === 'failed' ? ' failed' : '') : '')}
      aria-selected={onSelect ? !!selected : undefined}
      /* Hubchat's Ctrl+click (its MessageView.tsx): never on a control, a link, a file or a quote */
      onClick={onSelect ? (e: ReactMouseEvent<HTMLDivElement>) => {
        if (!(e.ctrlKey || e.metaKey) || (e.target as Element).closest?.(SELECT_SKIP)) return
        e.preventDefault(); onSelect()
      } : undefined}>
      <div className="dm-msg-row">
        <div className={'dm-bubble' + (notice ? ' notice' : '') + (m.urgent ? ' urgent' : '') + (ordinary ? '' : ' typed')
          + (mega ? ' megaphone' : '')}
          onContextMenu={(e: ReactMouseEvent<HTMLDivElement>) => {
            const anchor = e.currentTarget
            // A PLAIN WEB LINK has Hubchat's two entries first (USER 2026-11-25 m1454b39b8fd0): the link
            // itself is the menu's object, so the browser's (empty) menu does not take the press
            const link = (e.target as Element | null)?.closest?.('a[href]') as HTMLAnchorElement | null
            const href = link?.getAttribute('href') ?? ''
            if (link && anchor.contains(link) && /^https?:\/\//i.test(href)) {
              menu.open(e, () => [
                { label: 'Open link', title: href, onSelect: () => { window.open(href, '_blank', 'noopener') } },
                { label: 'Copy link', title: href, onSelect: () => {
                  void copyToClipboard(anchor, href).then(ok => toast([ok ? 'copied the link' : 'could not copy the link — clipboard unavailable'])) } },
                'sep' as const, ...entries(anchor)], link)
              return
            }
            // A PICTURE offers "Sketch on it", or "Edit sketch" when it carries a sketch: never both (docs/sketches.md).
            // Before its head is read the name decides; the read then corrects the open menu.
            const pic = onSketch ? (e.target as Element | null)?.closest?.('img.attach-thumb') as HTMLImageElement | null : null
            const src = pic?.getAttribute('src') ?? ''
            if (pic && onSketch && src && anchor.contains(pic)) {
              const name = pic.getAttribute('alt') || 'picture.png'
              const item = (): MenuEntry[] => [{ label: sketchAction(src, name) === 'edit' ? 'Edit sketch' : 'Sketch on it',
                onSelect: () => onSketch(src, name) }, 'sep' as const, ...entries(anchor)]
              const id = menu.open(e, item, pic)
              if (id !== undefined) void readSketchHead(src, name).then(() => menu.replace(item(), id))
              return
            }
            menu.open(e, () => entries(anchor)) }}>
          <span className="dm-sr">{entry.out ? 'You' : m.from}{notice ? ', notice' : ''}: </span>
          {/* Corner Unsend overlay: keeps exact top-right corner geometry (USER 2026-11-26 m3fe10fbaf0f9 & alpha.8)
              with Hubchat's UndoIcon and Unsend label (USER 2026-12-06 mee0ddfbe8aa9) */}
          {onUnsend && <button type="button" className="chip-x dm-retract" title={UNSEND_LABEL}
            aria-label={UNSEND_LABEL} onClick={onUnsend}><UndoIcon fontSize="inherit" /></button>}
          {/* in a project's chat: which agent wrote this, or which one it was written to */}
          {entry.via && <div className="dm-via">{entry.out && <span className="dim">to</span>}{sender(entry.via, m)}</div>}
          {system && !entry.out && <div className="dm-via dm-via-system"><span className="tier letter-chip t-system">S</span><b>System</b></div>}
          {/* a notice wears no label: its border says it (USER 2026-11-23
              mae2b1aa37a9b: "dont display the 'NOTICE' badge") */}
          {(label || m.urgent || queued || megaLabel || forwarded) && <div className="dm-labels">
            {forwarded && <span className="dm-kind dm-kind-forward"
              title={forwarded.items.length === 1 ? 'You forwarded a message here' : `You forwarded ${forwarded.items.length} messages here`}>
              <ForwardIcon fontSize="inherit" /> Forwarded</span>}
            {/* the project's own mark: its icon and colour, as everywhere a project is named */}
            {mega && <span className="dm-kind dm-kind-megaphone" title={megaTitle}><CampaignIcon fontSize="inherit" /> {mega.record ? megaLabel
              : <>Megaphone · <TierChip tier="project" agentName={mega.project} />{mega.project}</>}</span>}
            {label && <span className={'dm-kind dm-kind-' + (reply && !KIND_LABEL[m.kind] ? 'reply' : m.kind)}>{label}</span>}
            {m.urgent && <span className="urgentkind" title={m.urgent_reason ? `urgent — ${m.urgent_reason}` : 'urgent'}>urgent</span>}
            {queued && <span className="queuekind job-kind"
              title={`a job project ${queued.name}'s mail queue handed to this mailbox`}>project job · {queued.name}</span>}
          </div>}
          {m.urgent && m.urgent_reason && <div className="urgent-why">{m.urgent_reason}</div>}
          {/* the quote card says what is answered, and finds it in this chat: no "Context" fold (USER 2026-11-24 m78cc5cf2c677) */}
          <MailMessageBody m={m} standalone={!ordinary} org={slug} refs={refs} mdBase={mdBase} sender={sender}
            locateMail={locateMail} describeMail={describeMail} context={false} fileHref={fileHref} />
          <MailAttachments m={m} fileHref={fileHref} transfer={transfer} viewAction={onSketch ? (href, name) => ({
            label: sketchAction(href, name) === 'edit' ? 'Edit sketch' : 'Sketch on it', run: () => onSketch(href, name),
            relabel: readSketchHead(href, name).then(() => (sketchAction(href, name) === 'edit' ? 'Edit sketch' : 'Sketch on it')) }) : undefined} />
          {onAckJob && needsAck(queued) && <JobAckPane job={queued} onAck={onAckJob} target={m.from} slug={slug} toast={toast} />}
          {job && <div className={'dm-job dm-job-' + job.state} title={jobTitle}>
            {job.state === 'waiting' ? 'waiting in the queue'
              : job.state === 'dead' ? 'not delivered: nobody took it from the queue'
              : <>{job.state === 'done' ? 'acknowledged by' : 'held by'} {holder ? sender(holder, m) : 'a listener'}</>}
          </div>}
          <div className="dm-meta"><time dateTime={m.at} title={fmtFull(m.at)} aria-label={fmtFull(m.at)}>{fmtHm(m.at)}</time>
            {/* Hubchat's tick, after the time: one check, grey while sent, green once read */}
            {local ? (local.state === 'failed'
              ? <span className="dm-tick t-failed" role="img" title="Not sent" aria-label="Not sent"><WarnIcon fontSize="inherit" /></span>
              : <span className="dm-tick t-queued" role="img" title="Sending" aria-label="Sending"><ScheduleIcon fontSize="inherit" /></span>)
            : receipt && <span className={'dm-tick ' + (receipt.read ? 't-read' : 't-sent')} role="img"
              title={receipt.label} aria-label={receipt.label}><CheckIcon fontSize="inherit" /></span>}
          </div>
        </div>
        <div className="dm-actions">
          {canReact && <button type="button" className="iconbtn" title="React"
            aria-label="React" aria-haspopup="menu"
            onClick={e => { e.stopPropagation(); setPickerAnchor(prev => prev === e.currentTarget ? null : e.currentTarget) }}><AddReactionIcon fontSize="inherit" /></button>}
          {onReply && <button type="button" className="iconbtn" title={entry.out && job ? 'Follow up on this message' : 'Reply'}
            aria-label={entry.out && job ? 'Follow up on this message' : 'Reply'} onClick={onReply}><ReplyIcon fontSize="inherit" /></button>}
          {onForward && <button type="button" className="iconbtn" title="Forward" aria-label="Forward" onClick={onForward}><ForwardIcon fontSize="inherit" /></button>}
          <button type="button" className="iconbtn" title="Copy message text" aria-label="Copy message text" onClick={copy}><CopyIcon fontSize="inherit" /></button>
        </div>
      </div>
      {effectiveReactions && effectiveReactions.length > 0 && (
        <ReactionBar
          reactions={effectiveReactions}
          align={entry.out ? 'end' : 'start'}
          readonly={!canReact}
          onToggle={canReact ? onReact : undefined}
        />
      )}
      {canReact && onReact && (
        <ReactionPicker
          anchor={pickerAnchor}
          reactions={effectiveReactions}
          onPick={(emoji, mine) => { setPickerAnchor(null); onReact(emoji, mine) }}
          onClose={() => setPickerAnchor(null)}
        />
      )}
      {canReact && onReact && fullPicker && (
        <EmojiPicker
          anchorRect={fullPicker.rect}
          doc={fullPicker.doc}
          reactions={effectiveReactions}
          onPick={(emoji, mine) => { setFullPicker(null); onReact(emoji, mine) }}
          onClose={() => setFullPicker(null)}
        />
      )}
      {/* Hubchat's failed line, under the bubble: why, and its two answers */}
      {local?.state === 'failed' && <div className="dm-failed" role="alert">
        <WarnIcon fontSize="inherit" />
        <span>Not sent{local.error ? ': ' + local.error.replace(/\.$/, '') : ''}.</span>
        <button type="button" className="linkish" onClick={local.retry}>Retry</button>
        <button type="button" className="linkish" onClick={local.discard}>Discard</button>
      </div>}
      {menu.node}
    </div>
  )
}

/** AN AUDIENCE REQUEST IN ITS CHAT (USER 2026-11-23 mae2b1aa37a9b): who asks
 *  and why, with the two answers the classic mailbox's request row has.
 *  Writing in the message box below approves it too. */
function DmAudienceRequest({ peer, name, request, canWrite, onApprove, onDeny }: {
  peer: string; name: string; request: { reason: string; at: string }; canWrite: boolean
  onApprove: () => void; onDeny: () => void
}) {
  return (
    <div className="dm-msg in first dm-audreq" data-dm-request={peer}>
      <div className="dm-bubble dm-request" role="group" aria-label={`Audience request from ${name}`}>
        <div className="dm-labels"><span className="dm-kind dm-kind-audience"><HearingIcon fontSize="inherit" /> Audience request</span></div>
        <div className="dm-request-what"><b {...dmNameField(peer)}>{name}</b> asks for an audience with you{request.reason ? ':' : '.'}</div>
        {request.reason && <div className="dm-request-why">{request.reason}</div>}
        <div className="dm-request-acts">
          <button type="button" className="primary" onClick={onApprove}>Approve</button>
          <button type="button" onClick={onDeny}>Deny</button>
        </div>
        {canWrite && <div className="dm-request-hint dim">Writing to {name} below approves it too.</div>}
        {request.at && <div className="dm-meta"><time dateTime={request.at} title={fmtFull(request.at)} aria-label={fmtFull(request.at)}>{fmtHm(request.at)}</time></div>}
      </div>
    </div>
  )
}

/** A request in the timeline: open, it is answered here exactly as on the
 *  agent's desk or in the classic mailbox (the same card, the same submit);
 *  resolved, it is the answered card. In a chat each tab is its own bubble. */
function DmAsk({ entry, slug, tree, node, toast, refs, flash, selected, onSelect, onForward, onUnsend }: {
  entry: DmEntry; slug: string; tree: TreePayload; node?: DmNode
  toast: ToastFn; refs: RefRoutes; flash: number | null
  /** a question can be selected and forwarded as a message can; it goes as its text, never as a card to answer
   *  (USER 2026-11-29 m350d24bf7543, point 7). Absent on a request that asks no question. */
  selected?: boolean
  onSelect?: () => void
  onForward?: () => void
  /** unsend a pure-question answer while still pending, reopening the question card */
  onUnsend?: () => void
}) {
  const ask = entry.ask!
  const menu = useContextMenu(toast)
  return (
    <div data-dm-entry={entry.key}
      className={'dm-msg in first dm-ask' + (askIsOpen(ask) ? ' open' : ' done') + (flash != null ? ' flash' : '') + (selected ? ' sel' : '')}
      aria-selected={onSelect ? !!selected : undefined}
      onClick={onSelect ? (e: ReactMouseEvent<HTMLDivElement>) => {
        if (!(e.ctrlKey || e.metaKey) || (e.target as Element).closest?.(SELECT_SKIP)) return
        e.preventDefault(); onSelect()
      } : undefined}
      /* the card's own links keep their menus; anywhere else on it, the bubble menu actions */
      onContextMenu={onForward || onSelect || onUnsend ? (e: ReactMouseEvent<HTMLDivElement>) => {
        if (e.defaultPrevented || (e.target as Element).closest?.('a, input, textarea, [contenteditable="true"], [data-copy-agent-name]')) return
        menu.open(e, () => {
          const items: MenuEntry[] = [
            ...(onForward ? [{ label: 'Forward…', onSelect: onForward }] : []),
            ...(onSelect ? [{ label: selected ? 'Unselect' : 'Select', onSelect }] : []),
          ]
          if (onUnsend) {
            if (items.length) items.push('sep')
            items.push({ label: UNSEND_LABEL, icon: <UndoIcon fontSize="inherit" />, danger: true, onSelect: onUnsend })
          }
          return items
        })
      } : undefined}>
      <InboxAskCard ask={ask} slug={slug} tree={tree} node={node} toast={toast} refs={refs} layout="messages" />
      <div className="dm-meta"><time dateTime={ask.at} title={fmtFull(ask.at)} aria-label={fmtFull(ask.at)}>{fmtHm(ask.at)}</time></div>
      {menu.node}
    </div>
  )
}

/** NEW CHAT: the canvas's agents list (USER m1454e651500e, ruling 3; 2026-11-24
 *  m01b34826d073 "should be styled like the agents list on the canvas"): the
 *  same component in the same panel box (`.tray-panel`), with its rows, filter
 *  box, archived fold, active-only switch and agent menu. It sweeps out from
 *  the left over the chat list and fills that column, so it is never taller
 *  than the inbox, and the open chat stays in view beside it (USER
 *  m740c8cb361d0). Picking an agent opens its chat, and gives it an audience
 *  with the user first when it has none. Its close, Escape and a pick sweep it
 *  back; none of them closes the inbox or the window it is in. */
function DmNewChat({ tree, nodes, refs, open, closing, close, onClosed, onPick }: {
  tree: TreePayload; nodes: Map<string, DmNode>; refs: RefRoutes
  open: readonly DmChat[]
  closing: boolean
  close: () => void
  /** the sweep is back: take it away */
  onClosed: () => void
  onPick: (id: string) => void
}) {
  const [query, setQuery] = useState('')
  const [archived, setArchived] = useState(false)
  const [active, setActive] = useState(false)
  const map = nodes as unknown as Map<string, CanvasNode>
  const rows = trayRows(map, { query, archived, activeOnly: active })
  const registry = useAgentNavRegistry()
  const menu = useContextMenu()
  const has = new Set(open.filter(c => c.grant || c.topLevel || c.inherited).map(c => c.peer))
  // Escape is the sweep's while it is out (the frame's own Escape is under it on the stack)
  useEsc(close, !closing)
  const el = useRef<HTMLDivElement>(null)
  // a press outside closes it, as the canvas Agents List tray does (OrgCanvas closeOnOutsidePointer; USER
  // 2026-11-25 15:29:12Z md5374b20b620 "clicking off of the new chat agents list should collapse it as well as
  // clicking the x button"). Its own row menu portals to the body and stays inside. Capture only observes:
  // the press still reaches what it landed on.
  useEffect(() => {
    if (closing) return
    const doc = el.current?.ownerDocument ?? document
    const outside = (event: PointerEvent) => {
      const root = el.current
      if (!root) return
      if (event.target instanceof Node && root.contains(event.target)) return
      if (contextMenuBelongsTo(event.target, root)) return
      close()
    }
    doc.addEventListener('pointerdown', outside, true)
    return () => doc.removeEventListener('pointerdown', outside, true)
  }, [closing, close])
  useEffect(() => { if (!closing) el.current?.querySelector<HTMLInputElement>('.tray-filter')?.focus() }, [closing])
  // it leaves when its slide back ends; where nothing slides (reduced motion), at once
  useLayoutEffect(() => {
    if (!closing) return
    const node = el.current
    const name = node ? (node.ownerDocument.defaultView ?? window).getComputedStyle(node).animationName : ''
    if (!name || name === 'none') onClosed()
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [closing])
  return (
    <div ref={el} className={'tray-panel dm-newchat' + (closing ? ' closing' : '')} role="dialog" aria-label="New chat"
      onAnimationEnd={(e) => { if (closing && e.target === e.currentTarget) onClosed() }}>
      <div className="dm-newchat-bar">
        <b className="dm-newchat-title" title="Pick an agent to open its chat. One that cannot write to you yet is given an audience with you.">New chat</b>
        <ActiveAgentsFilter checked={active} onChange={setActive} />
        <button type="button" className="iconbtn dm-newchat-close" title="Close" aria-label="Close New chat"
          onClick={close}><CloseIcon fontSize="inherit" /></button>
      </div>
      <AgentTray map={map} rows={rows} query={query} onQuery={setQuery}
        archived={archived} onArchived={setArchived} onPick={onPick}
        filterLabel="Filter agents" refs={refs} compactAt={tree.compact_at}
        showQueuedModelBadge={false}
        rowProps={n => ({ 'data-dm-pick': n.id, 'data-dm-open': has.has(n.id) ? 'yes' : undefined })}
        onRowMenu={(e, n) => menu.open(e, () => registry?.current?.(n.id, e.currentTarget) ?? [])}
        empty={<div className="dim team-empty">no agents match these filters</div>} />
      {menu.node}
    </div>
  )
}

/** What the Forward sweep says of one message it forwards. `target` is all the engine is given. */
export interface DmForwardItem { target: ForwardTarget; who: string; at: string; brief: string; files: number }

/** FORWARD TO (USER 2026-11-29 14:39:28Z mb59e62f8fe56; rulings 14:57:14Z m350d24bf7543): New chat's sweep, the
 *  same agents list in the same panel box, where a press picks a chat or lets it go, any number of them. Under the
 *  list: what is forwarded, a note, the composer's notice switch, and Send. Ctrl+Enter (Command+Enter) sends from
 *  anywhere in it, the composer's own deliberate send key; a plain Enter keeps its place's meaning.
 *
 *  Every chat picked gets ONE mail from the user that carries the messages. The engine builds it from its own
 *  rows: this window names the messages by identity and nothing more (engine domain/forward.rs). The mail is
 *  ordinary user mail, so it wakes the agent unless it is a notice, it is a job in a project's queue, and an
 *  agent that could not write to the user is given an audience by it, as by any message from the user.
 *
 *  ⚠ THE ENGINE IS ASKED FIRST what would go (`checkForward`), and Send waits for its answer. It names the files
 *  that are gone and refuses what is over a limit before anything is sent; and an engine that does not know
 *  forwarding (a remote organization's older one) refuses the question, where it would have sent the note alone.
 *
 *  It closes by its own close and Escape, never by a press beside it: a note half written is not lost to a click. */
function DmForward({ slug, tree, nodes, refs, toast, items, from, closing, close, onClosed, onSent }: {
  slug: string; tree: TreePayload; nodes: Map<string, DmNode>; refs: RefRoutes; toast: ToastFn
  items: readonly DmForwardItem[]
  /** the chat the messages are in: not a place to forward them to */
  from: string
  closing: boolean
  close: () => void
  onClosed: () => void
  /** at least one chat took it: those that did, in the order picked, with the mail each was sent */
  onSent: (to: { peer: string; id?: string }[]) => void
}) {
  const [query, setQuery] = useState('')
  const [archived, setArchived] = useState(false)
  const [active, setActive] = useState(false)
  const map = nodes as unknown as Map<string, CanvasNode>
  const rows = trayRows(map, { query, archived, activeOnly: active })
  const registry = useAgentNavRegistry()
  const menu = useContextMenu()
  const enterKey = useComposerEnter()
  const [picked, setPicked] = useState<string[]>([])
  const [note, setNote] = useState('')
  const [notice, setNotice] = useState(false)
  const [sending, setSending] = useState(false)
  const targets = useMemo(() => items.map(i => i.target), [items])
  const [check, setCheck] = useState<{ ok: true; missing: string[] } | { ok: false; why: string } | null>(null)
  const nodesRef = useRef(nodes); nodesRef.current = nodes
  useEffect(() => {
    let live = true
    const cannot = 'this organization\u2019s engine cannot forward messages yet'
    const any = [...nodesRef.current.values()].find(n => n.state === 'live')?.id
    if (!any) { setCheck({ ok: false, why: 'there is no live agent or project to forward to' }); return }
    checkForward(slug, any, targets).then((r) => {
      if (!live) return
      if (r?.check !== true || !Array.isArray(r.forward?.items)) { setCheck({ ok: false, why: cannot }); return }
      setCheck({ ok: true, missing: r.forward.items.flatMap(it => (it.files ?? []).filter(f => !f.present).map(f => f.name)) })
    }).catch((e: Error) => { if (live) setCheck({ ok: false, why: /needs a body/.test(e.message) ? cannot : e.message }) })
    return () => { live = false }
  }, [slug, targets])
  useEsc(close, !closing)
  const el = useRef<HTMLDivElement>(null)
  useEffect(() => { if (!closing) el.current?.querySelector<HTMLInputElement>('.tray-filter')?.focus() }, [closing])
  // it leaves when its slide back ends; where nothing slides (reduced motion), at once
  useLayoutEffect(() => {
    if (!closing) return
    const node = el.current
    const name = node ? (node.ownerDocument.defaultView ?? window).getComputedStyle(node).animationName : ''
    if (!name || name === 'none') onClosed()
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [closing])
  /** why a row cannot be picked, in the words its tooltip and the toast say */
  const cannotPick = (id: string): string | null => {
    const n = nodes.get(id)
    if (!n || n.state !== 'live') return `${id} is retired and cannot be written to`
    if (id === from) return items.length === 1 ? 'the message is already in this chat' : 'the messages are already in this chat'
    return null
  }
  const pick = (id: string) => {
    const why = cannotPick(id)
    if (why) { toast([why]); return }
    setPicked(p => p.includes(id) ? p.filter(x => x !== id) : [...p, id])
  }
  const ready = picked.length > 0 && !sending && check?.ok === true
  const send = async () => {
    if (!ready) return
    setSending(true)
    const sent: { peer: string; id?: string }[] = [], refused: string[] = []
    const missing = new Set<string>()
    for (const id of picked) {
      try {
        const r = await forwardMessages(slug, id, targets, note.trim(), notice)
        if (r.accepted === false) throw new Error('the forward was not accepted')
        sent.push({ peer: id, id: typeof r.id === 'string' ? r.id : undefined })
        for (const f of r.missing ?? []) missing.add(f.name)
      } catch (e) { refused.push(`${id}: ${e instanceof Error ? e.message : String(e)}`) }
    }
    setSending(false)
    const what = items.length === 1 ? 'forwarded' : `forwarded ${items.length} messages`
    toast([`${what} to ${sent.length} of ${picked.length} chat${picked.length === 1 ? '' : 's'}` + (notice ? ' as a notice' : ''), ...refused,
      ...(missing.size ? [`not forwarded, no longer available: ${[...missing].join(', ')}`] : [])])
    if (sent.length) onSent(sent)
  }
  const first = items[0]
  const count = (n: number, word: string) => `${n} ${word}${n === 1 ? '' : 's'}`
  const whatSaid = !first ? '' : first.brief || (first.files ? count(first.files, 'file') : 'a message')
  const sendTitle = !picked.length ? 'Pick at least one chat' : check === null ? 'Checking what can be forwarded…'
    : check.ok === false ? `Cannot forward: ${check.why}`
    : `Forward ${count(items.length, 'message')} to ${count(picked.length, 'chat')}${notice ? ' as a notice' : ''} (${enterKey.hint})`
  return (
    <div ref={el} className={'tray-panel dm-forward' + (closing ? ' closing' : '')} role="dialog" aria-label="Forward to"
      onKeyDownCapture={(e) => {
        // Ctrl+Enter (Command+Enter) from the filter, a row or the note: the composer's send key with Enter set to
        // make a new line, so a plain Enter never sends from here. Taken before the row's button reads it as a press.
        if (!composerSendKey(e, 'newline')) return
        e.preventDefault(); e.stopPropagation()
        void send()
      }}
      onAnimationEnd={(e) => { if (closing && e.target === e.currentTarget) onClosed() }}>
      <div className="dm-newchat-bar">
        <b className="dm-newchat-title" title="Pick the chats to forward to. Each gets one message from you that carries what you forward. An agent that cannot write to you yet is given an audience with you by it, as by any message you send.">
          Forward to{picked.length ? ` · ${picked.length}` : ''}</b>
        <ActiveAgentsFilter checked={active} onChange={setActive} />
        <button type="button" className="iconbtn dm-newchat-close" title="Close (Esc)" aria-label="Close Forward"
          onClick={close}><CloseIcon fontSize="inherit" /></button>
      </div>
      <AgentTray map={map} rows={rows} query={query} onQuery={setQuery}
        archived={archived} onArchived={setArchived} onPick={pick}
        filterLabel="Filter agents" refs={refs} compactAt={tree.compact_at}
        showQueuedModelBadge={false}
        listProps={{ 'aria-multiselectable': true }}
        rowProps={n => ({ 'data-dm-pick': n.id, 'data-dm-picked': picked.includes(n.id) ? 'yes' : undefined,
          'data-dm-nopick': cannotPick(n.id) ? 'yes' : undefined, 'aria-selected': picked.includes(n.id) })}
        mainProps={n => ({ title: cannotPick(n.id) ?? (picked.includes(n.id) ? `do not forward to ${n.id}` : `forward to ${n.id}`),
          'aria-disabled': cannotPick(n.id) ? true : undefined })}
        onRowMenu={(e, n) => menu.open(e, () => registry?.current?.(n.id, e.currentTarget) ?? [])}
        empty={<div className="dim team-empty">no agents match these filters</div>} />
      <div className="dm-forward-foot">
        <div className="dm-forward-what" title={items.map(i => `${i.who}: ${i.brief || 'a message'}`).join('\n')}>
          <ForwardIcon fontSize="inherit" aria-hidden="true" />
          <span className="dm-forward-what-text">{items.length === 1
            ? <><b>{first!.who}</b>: {whatSaid}</>
            : <><b>{items.length} messages</b> · {first!.who}: {whatSaid}</>}</span>
        </div>
        {check?.ok === true && check.missing.length > 0 && <div className="dm-forward-warn" role="status">
          {check.missing.length === 1 ? `1 file is no longer available and will not be forwarded: ${check.missing[0]}`
            : `${check.missing.length} files are no longer available and will not be forwarded: ${check.missing.join(', ')}`}</div>}
        {check?.ok === false && <div className="dm-forward-warn failed" role="alert">Cannot forward: {check.why}</div>}
        <textarea className="dm-forward-note" rows={2} placeholder="add a note (optional)…" aria-label="A note to send with what you forward"
          value={note} onChange={e => setNote(e.target.value)}
          onKeyDown={(e) => { if (enterKey.sends(e) && ready) { e.preventDefault(); void send() } }} />
        <div className="dm-forward-acts">
          {/* the composer's own notice switch (canvas/mail.tsx MailReplyBox): its class, icons and words */}
          <button type="button" className={'cc-notice-toggle' + (notice ? ' armed' : '')}
            aria-label={notice ? 'Notice-send armed: this forward arrives as a passive notice' : 'Notice-send: forward this as a passive notice'}
            title={notice ? 'Notice-send armed: this forward will arrive as a passive notice without waking the recipient' : 'Forward this as a passive notice without waking the recipient'}
            aria-pressed={notice} onClick={() => setNotice(v => !v)}>
            {notice ? <NotificationsOffIcon fontSize="inherit" /> : <NotificationsIcon fontSize="inherit" />}
          </button>
          <button type="button" className="primary dm-forward-send" disabled={!ready} title={sendTitle} onClick={() => { void send() }}>
            {sending ? 'Forwarding…' : picked.length > 1 ? `Forward to ${picked.length} chats` : 'Forward'}</button>
        </div>
      </div>
      {menu.node}
    </div>
  )
}
