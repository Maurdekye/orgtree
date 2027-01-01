import { ReplySelectionSurface } from './replyselection'
import { plainMd } from './markdownmath'
import { useSelectionComposer } from './selectioncomposer'
import { PassageQuotes, SelectionDrafts } from './selectionpreview'
import { appendSelection } from '../replySelection'
import type { SelectionDraft, SelectionTarget } from '../replySelection'
import { MentionLanding } from './mentionlanding'
import { hasMailAttention } from '../mailattention'
import { askForMailbox, chatPeerOf, isChatMail, viewMailIn, VIEW_IN_CHAT } from '../mailboxpref'
import { isMailboxViewLabel, MAIL_COPY_UNLINKED, mailboxViewEntries } from './mailboxviews'
import { hasOpenMenuOrDialog } from '../dm/unsend'
import { agentNavElementAt } from './agentnav'
import { objectNavElementAt } from './objectnav'
import { focusComposerBackground } from '../composerfocus'
import { resizeComposer } from '../composerautosize'
import { readComposerDraft, writeComposerDraft } from '../composerdrafts'
import { readHistory, recordSent } from '../composerhistory'
import type { HistoryEntry } from '../composerhistory'
import { useHistoryNav } from '../composerhistorynav'
import { useReadOnLeave } from '../mailleave'
import { useSurfaceDocument } from '../popout'
import { beginOpen, useOpenCommit } from '../opentiming'
import { useRecordMailbox } from '../recordpanelhooks'
import { useMailboxHistory } from '../usemailhistory'
import { useStaging, StagingRows } from './staging'
// canvas/mail.tsx — the mail interfaces: the shared webmail MailList +
// MailFolders, a node's InboxView tab and its modal form (NodeInboxModal),
// the org-mailbox viewer (OrgInboxModal), and the org record. One mail
// interface everywhere (user ruling: the user's and the agents' inboxes
// function identically). Extracted verbatim from Canvas.tsx in the phase-3
// split.

import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react'
import type { CSSProperties, KeyboardEvent, MutableRefObject, ReactNode } from 'react'
import { useCheckWhenShort } from './loadmore'
import { mailTagKey, mailTagHue, mailMatchesTags, toggleMailTag } from './mailtags'
import { MailTagPicker } from './mailtagpicker'
import type { MailTagPickerProps } from './mailtagpicker'
import type { HubFeed, HubThread, InboxPayload, MailQueueState, MailReaction, NetLockdown, OrgInboxEntry, ToastFn, TreePayload } from '../types'
import { EmojiPicker, ReactionBar, ReactionPicker, canUserReactToMail, quickReactionStrip, type AnchorRect } from './reactions'
import {
  audienceAction, fileBase, fileUrl, getMailById, getNetLockdown, getOrgInbox, orgInboxRead,
  setNetLockdown, uploadFile,
} from '../api'
import { getOrgThreads } from '../api'
import type { MailTransfer } from '../api'
import { AttachThumb, fmtBytes, isImg } from './img'
import { carriedPicture, parseDoc, readSketchHead, SKETCH_KEY, usablePicture, type Made, type SketchOpener, type SketchRequest } from './sketch'
import { readTextChunk } from './pngmeta'
import type { LightboxAction } from './lightbox'
import { SketchSheet } from './sketchsheet'
import { fileTransferView, TransferPanel, type TransferSummary } from './transfers'
import {
  ArrowUpIcon, AttachIcon, BlockIcon, CampaignIcon, CloseIcon, DownloadIcon, FileIcon, ForwardIcon, HearingIcon,
  MailIcon, NotificationsIcon, NotificationsOffIcon, PublicIcon, ScheduleIcon,
} from '../icons'
import {
  audienceGrantTooltip, EXTERN, EXTERN_WEAK, isMailNotice, isSystemNotice, jumpKey, md, pileNotices, providerOf, SYSTEM, USER,
  useEsc, useHideRetired, ACTING_HOLDER_TIP } from './shared'
import type { CanvasNode, MailRow } from './shared'
import { AgentLink, AgentName } from './identity'
import { megaphoneWords } from './inboxwarning'
import { WatchdogLink } from './watchdoglink'
import { HubContactChip, requestTranscriptMail, useAgentMentions, useOrgMentionCandidates } from './agentmentions'
import { hubThreadsOf, mailRowThread, sameThread, threadChips, threadPeer, threadPictureWhyNot, threadViewState, threadsKnown, threadsSig } from './hubthreads'
import { OrgThreadsTab, ThreadLink } from './hubthreadsui'
import { OrgFeedsTab } from './feedstab'
import { openThreadPictureEditor } from './threadpictures'
import { ConnectionList, NO_RECENCY, UnblockCheck, hubDotTitle } from './connectionlist'
import { hubListControls, useOrgBlocks } from './orgblocks'
import { LockdownPanel } from './lockdownpanel'
import { composerTarget, ObjectReplyDraft, useObjectComposer } from './composerobjects'
import type { ComposerObject } from './composerobjects'
import type { ReplyTarget } from '../generated/events'
import { RefMdBody } from './refmd'
import { refToken, resolveRef, worldOfMail, worldWrittenBy } from './reflinks'
import { parseRef } from './workrefs'
import { mailMenuEntries, mailTooltipProps } from './mailidentity'
import { mailTitle } from './mailtitle'
import { JobAckPane, needsAck } from './jobackpane'
import { UserMention, isUserName } from './usermention'
import { ListAge } from './listage'
import type { RefWorld, ResolvedRef } from './reflinks'
import { useComposerEnter } from '../enterkey'
import { isMacPlatform } from '../shortcuts'
import { isMobile } from '../mobile'
import { closeIfCentred, PinFrame } from './modalpin'
import { instanceKind } from '../modalkinds'
import { CollapsibleMailer } from './narrowlist'
import { MailItemBoundary, Rendered } from './mailitemboundary'
import { CopyFeedback, copyToClipboard, useContextMenu } from './contextmenu'
import { openSelectedRowMenu } from './panelsteps'
import type { MenuEntry, MenuItem } from './contextmenu'
import { MAIL_COPY_FAILED, fetchMailRowForCopy, mailRowCopyText, mailRowNeedsFullFetch, resolveFullMailCopyText } from './copytext'
import type { CopyableMailRow } from './copytext'
import { fmtFull, fmtShort } from '../timefmt'
import { ViaName } from '../people'
import { decodeEventRow } from '../events/decode'
import { projectEvent } from '../events/project'
import { noticeSummary } from '../events/change'
import type { EventView } from '../events/project'
import { EventCard, eventSurface } from '../events/card'
import { MailReplyPreview, recordedMailReply } from './mailreply'
import type { LocateMail } from './mailreply'
import { ReplyPreviewFrame } from './replypreview'
import { feedDigestBrief } from './feeddigest'
import { forwardBrief, forwardedFiles, mailForward, ownFiles } from './forwardmail'
import { centerTranscriptTarget } from './deskscroll'
import type { InboxSelectionRequest } from '../inboxselection'

// One mail interface, everywhere (user ruling: the user's and the agents'
// inboxes function identically), laid out like a webmail client: the list on
// the left (sender · time · truncated brief — mails have no subjects), the
// selected message opened in the reading pane on the right. Unread mail is
// HIGHLIGHTED but never moved.
export interface MailListProps {
  /** the user's own mailbox: its received rows carry no `to`, and every one is the user's (mailboxpref chatPeerOf) */
  userBox?: boolean
  /** an agent's or project's own mailbox: the user's mail in it without a `to` is to this one (mailboxpref chatPeerOf) */
  boxOwner?: string
  /** Org outbox attribution owns the header's left side; metadata trails it. */
  compoundHeader?: boolean
  selectionRequest?: InboxSelectionRequest
  /** a filter the host asks for (the org mailbox's view of one address): set
   *  in the filter box on mount and on each new seq, then the reader's own */
  filterRequest?: { text: string; seq: number } | null
  hiddenUnread?: {count:number;onOpen:()=>void}
  hideMailReplyKind?: boolean
  /** a project's own mailbox (projectdesk.tsx): every row that has chips
   *  carries them on the meta line, as a row with a queue state does
   *  anywhere, so its rows read alike whether or not an agent holds them */
  projectMail?: boolean
  tagFilter?: MailTagPickerProps
  onLoadMore?: () => void
  hasMore?: boolean
  loadingMore?: boolean
  org?: string
  pending?: MailRow[]
  delivered?: MailRow[]
  waitLabel?: ReactNode
  /** custom head-identity renderer; receives the counterparty id + the mail */
  sender?: (id: string, m: MailRow) => ReactNode
  /** custom LIST-ROW identity renderer, for the one call site whose `sender`
   *  is a compound line ("@agent as @org → @recipient") that would not fit a
   *  row.
   *
   *  ⚠ IT DEFAULTS TO `sender`, AND THE DIRECTION OF THAT DEFAULT IS THE
   *  POINT. The row and the reading pane name the same party, so a call site
   *  that declared its counterparty plain text — the org mailbox, whose peers
   *  came from OUTSIDE this org — gets plain text in the row too, WITHOUT
   *  having to remember a second prop. Forgetting `rowSender` can only ever
   *  make the row agree with the pane; it can never make the row resolve an
   *  identity the pane refused to. */
  rowSender?: (id: string, m: MailRow) => ReactNode
  outgoing?: boolean
  onRead?: (m: MailRow) => void | Promise<unknown>
  /** `notice` is set only when the reply box's notice toggle was armed at
   *  send; the host forwards it to its own send call. */
  onReply?: (m: MailRow, text: string, attachments?: string[], notice?: boolean, targets?: MailRow[], objectTarget?: ReplyTarget, selections?: SelectionTarget[]) => void
  /** Fixed-transcript callers omit this. The global user inbox supplies the
   * recipient agent so a collected reply cannot span several transcripts. */
  replyConversation?: (m: MailRow) => string
  /** Which rows may be answered from here. Default: incoming mail from a
   *  plain agent id (the @-sentinels route elsewhere). */
  canReply?: (m: MailRow) => boolean
  /** The user's inbox only (docket let-the-user-manually-hold-a-number-of-a-project):
   *  acknowledge a job the project's mail queue handed the user, with the reply
   *  to its sender when there is one. Present, a job of an ACK-mode queue shows
   *  the acknowledge pane in place of the reply box (`JobAckPane`). */
  onAckJob?: (m: MailRow, reply?: string, opts?: { attachments?: string[]; notice?: boolean; objectTarget?: ReplyTarget }) => Promise<unknown>
  onRetract?: (m: MailRow) => void
  /** User-inbox-only permanent deletion. Other MailList surfaces omit it. */
  onDeleteUserMail?: (m: MailRow) => void
  /** User-inbox-only emoji reaction toggle + optimistic reactions lookup. Read-only mailboxes omit both. */
  onReact?: (m: MailRow, emoji: string, currentlyMine: boolean) => void
  reactionsOf?: (m: { id?: string; reactions?: MailReaction[] }) => readonly MailReaction[] | undefined
  jumpTo?: string | null
  /** Only human per-message unread mail opts in; agent delivery is not read state. */
  selectOldestUnread?: boolean
  /** User inbox only: restore a prior selection after its owner verifies that
   *  no new mail arrived and that the row is still included by current filters. */
  restoreSelectionId?: string | null
  /** Called when an inbox mail is selected into the reading pane. */
  onOpenMail?: (id: string) => void
  /** the REQUEST's identity: a repeat click on the same target is a new
   *  request, an unrelated repoll is not (`jumpKey`) */
  jumpSeq?: number | null
  /** ASK FOR ONE MESSAGE BY ID, when a reference lands outside the loaded
   *  window. Omitted = this surface cannot ask, and it then says only that
   *  the message is not in the folder rather than that it does not exist. */
  lookup?: (id: string) => Promise<MailRow | null>
  /** the exact lookup answered. The owner of the folders decides where that
   *  message belongs — this list only knows it was not in its own window. */
  onFound?: (m: MailRow) => void
  /** the FOLDER OWNER's question about `jumpTo`, for a list that has no
   *  `lookup` of its own and so is not the one asking. Such a list can only
   *  say "not in this folder", which is an answer about the message and is
   *  not one to give while the question is open or has failed. Set with
   *  `onAskRetry`; never with `lookup`, which makes this list the asker. */
  askState?: 'asking' | 'failed' | null
  /** re-ask the OWNER's question: the retry the failure notice offers */
  onAskRetry?: () => void
  /** FR-21: the mail rides along so a call site whose files live under the
   *  SENDER's scratch (the user inbox — each row a different agent's outbox)
   *  can key the URL on `m.from`; fixed-node call sites ignore it. Returning
   *  '' declares THIS row's files unreachable (e.g. a Sent row whose
   *  recipient is unknown) — its attachments fall back to plain chips. */
  fileHref?: (path: string, m: MailRow) => string
  /** the /file URL prefix relative `![](…)` image srcs in THIS row's body
   *  resolve against (md's imgBase) — same per-row keying as fileHref;
   *  '' = don't resolve */
  mdBase?: (m: MailRow) => string
  /** custom reading-pane body — return non-null to REPLACE the md body AND
   *  the reply UI (asks: the response form IS the body, user ruling
   *  2026-08-04). Null falls through to the normal rendering. */
  renderBody?: (m: MailRow) => ReactNode | null
  /** per-ROW status mark (redteam §9.2: the delivery glyph lived only in the
   *  reading pane, so finding the one wedged send meant opening every mail) */
  rowMark?: (m: MailRow) => ReactNode
  /** user ruling 2026-09-05: agent identities in right pane metadata are clickable jumps */
  onFocusAgent?: (agentId: string) => void
  /** the model chip beside a sender's name. A RESOLVER, not a map: a caller
   *  that cannot answer omits it and no chip is drawn, which is the honest
   *  outcome rather than a guessed one. */
  tierOf?: (id: string) => string | null | undefined
  /** does the tree on screen hold a node by this id? EXISTENCE, never tier:
   *  a real agent whose model is unknown still navigates, without a chip.
   *  Omitted = this caller cannot say, so no local jump is claimed. */
  hasAgent?: (id: string) => boolean
  /** this org's nodes for the rows' "View in …" entries only (a list that does not draw names as links): an agent, a
   *  project, or not on the canvas (retired). Falls back to hasAgent/tierOf. */
  nodeKind?: (id: string) => 'agent' | 'project' | undefined
  /** canonical references (`@item:org/slug`) inside the READING PANE's body.
   *  A body is rendered markdown, not React children, so this is the DOM pass
   *  in refmd.tsx rather than the ordinary renderer.
   *
   *  ⚠ ONE OPTION, NOT TWO. The world says what a token resolves to and the
   *  handler says what happens when it is clicked; a caller that supplies
   *  neither gets plain prose, which is the honest rendering for a surface
   *  with nowhere to send anybody. */
  refs?: { world: RefWorld; onOpen?: (r: ResolvedRef) => void }
  /** the canonical `@mail:` token for a row, for the context menu's "Copy
   *  reference" (2026-09-07). The FOLDER OWNER knows which box a row is in;
   *  this list does not. Omitted, or answering null, the entry is absent —
   *  a Sent folder holds COPIES of mail that lives in other boxes, so it has
   *  no reference of its own to offer, and a made-up one would be worse
   *  than none (the rule refs.py's `mail()` already follows). */
  refOf?: (m: MailRow) => string | null
  /** the surface's toast, for the menu's copy confirmations */
  toast?: ToastFn
  /** MODAL SURFACES ONLY. A modal can be pinned, resized and popped out down
   *  to 320px, and at those widths the list beside the reading pane is not a
   *  list any more — so it collapses into an overlay panel (narrowlist.tsx).
   *  The agent desk draws the same list at a size it controls itself and
   *  keeps the persistent column, so this is opt-in rather than automatic. */
  collapsible?: boolean
}

/** What a mail row's context menu can do on its surface. Each action is one
 *  the row or its reading pane already performs there; an omitted action is
 *  not offered. */
export interface MailRowMenuActions {
  /** the row is open in the reading pane, so the first entry closes it */
  selected: boolean
  open: () => void
  close: () => void
  /** where this surface can answer the row (never an ask) */
  reply?: () => void
  /** offered for an unread mail with an id (never an ask) */
  markRead?: () => void
  /** offered for an undelivered mail with an id */
  retract?: () => void
  /** delete the reader's own copy (never an ask) */
  remove?: () => void
  /** a mail between the user and an agent or project: that chat, with it flashed (mailboxpref viewMailIn) */
  viewInChat?: () => void
  /** THE MAIL'S OTHER PLACES (mailboxviews.ts), where the surface knows them: replaces viewInChat */
  views?: MenuItem[]
  /** quick-emoji reaction strip at the top of the menu (omitted on read-only mailboxes) */
  react?: (emoji: string, currentlyMine: boolean) => void
  /** "+" button at the end of the quick-emoji strip opening the full searchable emoji picker */
  reactMore?: (rect: AnchorRect, doc: Document) => void
}

/** Where the copy entries copy from and to. */
export interface MailRowCopyContext {
  /** its document owns the clipboard, so a popped-out list copies there */
  el: Element | null
  org: string
  /** the list's own exact lookup for a body it holds only in part */
  lookup?: (id: string) => Promise<MailRow | null>
  toast?: ToastFn
  /** the row's reference token; null where the surface has none */
  reference: string | null
}

/** The Inbox's confirmation before deleting the user's copy of a received
 *  mail. App.tsx and the Attention view ask it word for word. */
export const DELETE_USER_MAIL_CONFIRM = 'Delete this message from your inbox? This permanently removes your copy.'

/** THE MAIL ROW'S CONTEXT MENU (contextmenu.tsx, 2026-09-07): select, reply
 *  (the pane's box), mark read (the click-off rule, made explicit), retract
 *  (the row's own ✕), delete, then copy text and copy reference. One builder
 *  for every list of mail rows: MailList and the Attention view's urgent mail
 *  and question rows (UX symmetry #1, USER 2026-10-29 m72500eeca0c0). */
export function mailRowMenuEntries(m: MailRow, a: MailRowMenuActions, c: MailRowCopyContext): MenuEntry[] {
  const profile = 'operator'
  const { el, toast, lookup } = c
  const entries: MenuEntry[] = [
    ...(a.react && canUserReactToMail(m) ? [quickReactionStrip(m.reactions, a.react, a.reactMore), 'sep' as const] : []),
    a.selected ? { label: 'Close', onSelect: a.close } : { label: 'Open', onSelect: a.open },
    ...(m.id && !m._ask ? a.views ?? (a.viewInChat ? [{ label: VIEW_IN_CHAT, onSelect: a.viewInChat }] : []) : []),
  ]
  if (a.reply && !m._ask) entries.push({ label: 'Reply', onSelect: a.reply })
  if (a.markRead && m._wait && m.id && !m._ask) entries.push({ label: 'Mark as read', onSelect: a.markRead })
  if (a.retract && m._wait && m.id) entries.push({ label: 'Retract (undelivered)', onSelect: a.retract })
  if (a.remove && m.id && !m._ask) entries.push({ label: 'Delete', onSelect: a.remove })
  const copied = (what: string) => (ok: boolean) => toast?.([ok ? `copied ${what}` : `could not copy ${what} — clipboard unavailable`])
  const copyRow = m as CopyableMailRow
  const immediateBody = mailRowCopyText(copyRow, profile)
  const needsFetch = mailRowNeedsFullFetch(copyRow)
  const canCopy = Boolean(immediateBody.trim() !== '' || needsFetch)
  const copyMessage = () => {
    const done = (fullText: string) => {
      if (!fullText.trim()) {
        toast?.(['could not copy — message is empty'])
        return
      }
      void copyToClipboard(el, fullText).then(copied('the message text'))
    }
    if (needsFetch) {
      const slug = c.org
      const nodeHint = typeof m.to === 'string' && !m.to.startsWith('@') ? m.to
        : typeof m.from === 'string' && !m.from.startsWith('@') ? m.from : undefined
      void resolveFullMailCopyText(
        copyRow,
        async (id, chunk) => {
          if (chunk === undefined && lookup) {
            try {
              const looked = await lookup(id)
              if (looked) return looked as CopyableMailRow
            } catch { /* fall through to fetchMailRowForCopy */ }
          }
          if (!slug) return null
          return fetchMailRowForCopy(slug, id, { node: nodeHint, chunk })
        },
        profile,
      ).then(done).catch(() => toast?.([MAIL_COPY_FAILED]))
      return
    }
    done(immediateBody)
  }
  const ref = c.reference
  return mailMenuEntries({ leading: entries, copy: copyMessage, canCopy, reference: ref,
    copyReference: () => { if (ref) void copyToClipboard(el, ref).then(copied('the reference ' + ref)) } })
}

const MAIL_WINDOW = 40

export function MailList({ org, pending = [], delivered = [], waitLabel, sender, rowSender,
  compoundHeader,
  outgoing, onRead, onReply, onAckJob, replyConversation, canReply: canReplyTo, onRetract, onDeleteUserMail, onReact, reactionsOf, jumpTo, jumpSeq, selectOldestUnread, restoreSelectionId, onOpenMail, lookup, onFound,
  askState, onAskRetry, fileHref, mdBase, renderBody, rowMark,
  onFocusAgent, tierOf, hasAgent, nodeKind, refs, refOf, toast, collapsible, tagFilter, onLoadMore, hasMore, loadingMore, hideMailReplyKind,selectionRequest,hiddenUnread,
  projectMail, filterRequest, userBox, boxOwner }: MailListProps) {
  // ONE order, by send time, always — never grouped, never re-grouped.
  //
  // Unread used to sort as its own block on top, which meant the list
  // reordered itself AS YOU READ IT: every mail you opened jumped out of the
  // top group and down into the body, moving everything around it (user bug
  // 2026-08-03: "that keeps reordering them as i read them which is
  // confusing"). Reading is now a purely visual change — the row highlights
  // and stays exactly where it was.
  //
  // Sorting by SEND time rather than trusting list position stays, and matters
  // independently: the user-mail archive was appended in READ order, so
  // position was click order, not chronology (user bug 2026-08-02). Sorting
  // here also repairs archives already written out of order, which a
  // server-side fix alone cannot. `at` is ISO-8601 Z, so a plain string
  // compare IS a time compare.
  //
  // `pending` and `delivered` still arrive as separate lists because they are
  // different server-side facts (undelivered vs delivered); `_wait` carries
  // that distinction into the row's styling, which is now all it drives.
  const profile = 'operator'
  const [replyTargets, setReplyTargets] = useState<MailRow[]>([])
  const [replyError, setReplyError] = useState('')
  const [fullPicker, setFullPicker] = useState<{ m: MailRow; rect: AnchorRect; doc: Document } | null>(null)
  useEffect(() => { setReplyTargets([]); setReplyError('') }, [org, outgoing])
  const collectReply = (m: MailRow) => {
    if (!m.id) { setReplyError('This message has no durable reply reference yet.'); return false }
    if (replyConversation && replyTargets.some(r => replyConversation(r) !== replyConversation(m))) { setReplyError('A multi-reply can only answer messages in one conversation.'); return false }
    if (replyTargets.some(r => r.id === m.id)) return true
    if (replyTargets.length >= 50) { setReplyError('A multi-reply can answer at most 50 messages.'); return false }
    setReplyTargets([...replyTargets, m]); setReplyError(''); return true
  }
  const views = new WeakMap<MailRow, EventView | null>()
  const typedView = (m: MailRow) => {
    if (views.has(m)) return views.get(m)!
    const result = decodeEventRow(m, profile)
    const view = result.kind === 'known' ? projectEvent(result.event, m.from) : null
    views.set(m, view)
    return view
  }
  const messageContent = (m: MailRow, standalone = false) => {
    const world = worldOfMail(refs?.world, m)
    const decoded = decodeEventRow(m, profile)
    return decoded.kind === 'legacy'
      ? <RefMdBody className={'mailer-body md' + (standalone && isMailNotice(m) ? ' event-notice' : '')} html={md(m.body, mdBase?.(m) || undefined)}
          world={world} onOpen={refs?.onOpen} />
      : <div className="mailer-body"><EventCard part={standalone ? undefined : "body"} row={m} profile={profile}
          hideKind={hideMailReplyKind && decoded.kind === 'known' && decoded.event.variant === 'reply.mail'}
          org={org ?? refs?.world.org ?? ''} imgBase={mdBase?.(m) || undefined}
          world={world} onOpen={refs?.onOpen} actor={id => S(id, m)} /></div>
  }
  const newestFirst = (a: MailRow, b: MailRow) =>
    (a.at ?? '') < (b.at ?? '') ? 1 : (a.at ?? '') > (b.at ?? '') ? -1 : 0
  const all = [
    ...pending.map((m) => ({ ...m, _wait: true })),
    ...delivered,
  ].sort(newestFirst)
  // selection is BY IDENTITY, not index. The list no longer reshuffles on
  // read, but identity is still the right key: the window pages, the filter
  // narrows, and new mail arrives — an index would silently land elsewhere
  const keyOf = (m: MailRow | undefined) =>
    m?.id ?? `${m?.at}|${m?.from}|${(m?.body ?? '').slice(0, 24)}`
  // jumpTo (user spec 2026-07-31): a chat's inline mail link opens the box
  // SELECTED on that mail — identity selection means the reading pane shows
  // it; the scroll + flash happen on the row ref below. Human unread inboxes
  // select their oldest unread mail on this initial, loaded mount only. If no
  // unread mail exists, fall back to the oldest unanswered request. All-read
  // and agent-delivery folders keep the unselected opening; later arrivals
  // never steal the selection. Clicking a selected row still deselects it.
  const [initialSelection] = useState(() => {
    if (!selectOldestUnread || jumpTo || outgoing || selectionRequest) return undefined
    const oldestFirst = [...all].reverse()
    return oldestFirst.find(m => m._wait && !m._ask)
      ?? oldestFirst.find(m => m._wait && m._ask)
  })
  const [selId, setSelId] = useState<string | null>(jumpTo ?? selectionRequest?.id ?? (initialSelection ? keyOf(initialSelection) : null))
  // ⚠ WHICH JUMP HAS BEEN HANDLED, NOT WHETHER ONE HAS. A boolean latch meant
  // the FIRST link into an open mailbox worked and every one after it did
  // nothing at all — the box was already mounted, so the initial `useState`
  // never ran again and the latch was already spent. Holding the id makes a
  // second click on a different reference move the selection and scroll again,
  // and a repeat click on the SAME one stay put.
  // ⚠ THE LATCH IS ON THE REQUEST, NOT ON THE TARGET: comparing ids alone
  // refuses a second deliberate click on the same message once the reader has
  // selected something else. The latch still exists, or every poll drags them
  // back to a row they moved away from.
  const jumpedRef = useRef<string | null>(jumpKey(jumpTo, jumpSeq))
  // scrolling is tracked SEPARATELY from selecting. They are handled in
  // different places — an effect and a row ref — and a single latch shared
  // between them means whichever fires first spends it for the other.
  const scrolledRef = useRef<string | null>(null)
  useEffect(() => {
    const key = jumpKey(jumpTo, jumpSeq)
    if (!jumpTo || key === jumpedRef.current) return
    jumpedRef.current = key
    setSelId(jumpTo)
  }, [jumpTo, jumpSeq])
  // №26: hunting an hour-old message decayed your unread set click by click —
  // a plain client-side filter over sender+body, no index, no server
  const [q, setQ] = useState(filterRequest?.text ?? '')
  const filterSeq = filterRequest?.seq
  useEffect(() => { if (filterRequest) setQ(filterRequest.text) }, [filterSeq])   // eslint-disable-line react-hooks/exhaustive-deps
  // windowed like the transcript: a long-lived org's folders grow without
  // bound and every row is a live DOM node. Newest MAIL_WINDOW render, the
  // rest page in. ⚠ the filter runs over the WHOLE set before the window, so
  // hunting an old message never depends on how far you have paged.
  const [vis, setVis] = useState(() => Math.max(MAIL_WINDOW,
    initialSelection ? all.findIndex(m => keyOf(m) === keyOf(initialSelection)) + 1 : 0))
  // ONE page per commit. A flick emits a burst of scroll events and React
  // batches them, so every event in the burst reads the same `vis` and every
  // one of them adds a window: measured at eight events rendering a whole
  // 200-row folder in a single gesture, which is exactly the windowing this
  // exists to provide, gone. `vis` growing monotonically stops it oscillating
  // — it never stopped it over-shooting. The latch clears on the commit that
  // renders the page, so a gesture that keeps going keeps paging.
  const paging = useRef(false)
  useEffect(() => { paging.current = false }, [vis])
  const isAgentId = (id: string) => Boolean(id && !id.startsWith('@') && id !== USER && id !== 'system' && id !== 'SYSTEM')
  const defaultIdentity = (id: string, m?: MailRow) => {
    // the user as the SENDER of this row: someone else's mail carries their name (people.tsx)
    if (id === USER) return <span>@user{m && (m.from === USER || m.from === 'user') && <ViaName via={m.via} />}</span>
    if (id.startsWith('@net:') || id.startsWith('@org:')) return <HubContactChip address={id} />
    if (!isAgentId(id)) return <span>{id}</span>
    // …and neither is a name this tree does not hold: a since-retired agent or
    // an id off an archived envelope was drawn as a jump that focused nothing.
    // No resolver = the caller cannot vouch for the id, so no jump is offered.
    // ⚠ CALLED WITH THE ID ALONE, NEVER HANDED OVER WHOLE. `AgentName` invokes
    // `onFocus(id, event)` because pins.tsx has to tell a pointer activation
    // from a keyboard one. `onFocusAgent` is declared `(agentId: string) =>
    // void`, and the value behind it at the desk is `centerOn(id, z = null)` —
    // so passing the function straight through delivered the CLICK EVENT AS
    // THE ZOOM, and navigation landed nowhere. TypeScript cannot see it: a
    // one-argument function is assignable to a two-argument slot, and a
    // trailing optional parameter makes centerOn assignable to the
    // one-argument declaration, so two legal steps compose into a call nobody
    // declared. Measured in a hydrated browser by coordinator-astra at
    // 392767b, and reproduced on the real camera by mailnav.test.tsx §1.
    // Omitted, not stubbed, when there is nowhere to go.
    const focus = onFocusAgent
    return <AgentName id={id} tier={tierOf?.(id)}
      onFocus={hasAgent?.(id) && focus ? (aid: string) => focus(aid) : undefined} />
  }
  const S: (id: string, m: MailRow) => ReactNode = sender ?? defaultIdentity
  // user ruling 2026-09-05, reiterated: the model chip and the click-to-desk
  // belong on the sender in the LIST as well as in the reading pane — the row
  // is the surface you read a mailbox from, and it was the bare name.
  const R: (id: string, m: MailRow) => ReactNode = rowSender ?? S
  // Routing still uses the stored sender/recipient. Canonical authorship is a
  // display fact: engine-authored rows may be routed from USER.
  const partyOf = (m: MailRow) => (outgoing ? m.to : m.from)
  const monitorOf = (m: MailRow) => {
    const event = !outgoing && typedView(m)?.event
    return event && event.actor.kind === 'watchdog' && event.object?.kind === 'watchdog'
      && event.object.id === event.actor.id ? event.object : null
  }
  const displayParty = (m: MailRow) => {
    const monitor = monitorOf(m)
    if (monitor) return monitor.name.trim() || monitor.id
    const actor = !outgoing && typedView(m)?.event.actor
    return actor ? actor.kind === 'user' ? USER : actor.kind === 'system' ? SYSTEM : actor.id : partyOf(m)
  }
  const rowParty = (m: MailRow) => {
    const monitor = monitorOf(m)
    // A recorded monitor name is a label, never an agent id. Reuse its typed
    // identity/route even when a live agent happens to have the same name.
    return monitor ? <span className="mail-monitor-sender"
      title={`monitor ${monitor.name || monitor.id} · ${monitor.id.includes('/') ? monitor.id : `${monitor.owner}/${monitor.id}`}`}>
      <WatchdogLink id={monitor.id} owner={monitor.owner} name={displayParty(m)!} org={monitor.org} />
    </span> : R(displayParty(m)!, m)
  }
  const qn = q.trim().toLowerCase()
  const tagged = tagFilter?.selected.length ? all.filter(m => mailMatchesTags(m.tags,tagFilter.selected)) : all
  const shown = qn
    ? tagged.filter((m) => String(partyOf(m) ?? '').toLowerCase().includes(qn)
      || String(displayParty(m) ?? '').toLowerCase().includes(qn)
      || String(monitorOf(m)?.id ?? '').toLowerCase().includes(qn)
      || String(m.body ?? '').toLowerCase().includes(qn))
    : tagged
  const filterKey=JSON.stringify([org??'',tagFilter?.selected.map(mailTagKey).sort()??[],qn])
  const previousFilter=useRef(filterKey)
  useEffect(()=>{
    const changed=previousFilter.current!==filterKey
    previousFilter.current=filterKey
    if(changed&&selId!==null&&!jumpTo&&!shown.some(m=>keyOf(m)===selId))setSelId(null)
  },[filterKey,selId,jumpTo,shown])
  // …then consecutive system notices fold into one ROW (user, 2026-08-28).
  // AFTER the filter, because the fold is about what is on screen: filtering
  // to "@system" should show you the pile, not a run broken by rows the
  // filter removed. Before the window, so `vis` pages entries and not
  // members — otherwise a 40-notice run would spend a whole page on one row.
  const piles = pileNotices(shown, (a, b) => {
    if(JSON.stringify(a.tags??[])!==JSON.stringify(b.tags??[]))return false
    const left = typedView(a), right = typedView(b)
    if (!left || !right) return decodeEventRow(a, profile).kind === 'legacy'
      && decodeEventRow(b, profile).kind === 'legacy'
    return left.event.variant === right.event.variant
      && left.event.object?.kind === right.event.object?.kind
  })
  const restoreAttempted = useRef(false)
  useEffect(() => {
    if (restoreAttempted.current || !selectOldestUnread || jumpTo || outgoing || !restoreSelectionId) return
    restoreAttempted.current = true
    const rowIndex = piles.findIndex((group) => group.some((m) => keyOf(m) === restoreSelectionId))
    if (rowIndex < 0) return // absent, unretained, or excluded by the active filters
    setSelId(restoreSelectionId)
    setVis((n) => Math.max(n, rowIndex + 1))
  }, [piles, restoreSelectionId, selectOldestUnread, jumpTo, outgoing])
  const selectionHandled=useRef<string|null>(null)
  useEffect(()=>{
    if(!selectionRequest||jumpTo||selectionHandled.current===selectionRequest.key)return
    selectionHandled.current=selectionRequest.key;setSelId(selectionRequest.id)
  },[selectionRequest?.key,jumpTo])
  useEffect(()=>{
    const id=jumpTo??selectionRequest?.id
    if(!id)return
    const index=piles.findIndex(group=>group.some(m=>keyOf(m)===id))
    if(index>=0)setVis(n=>Math.max(n,index+1))
  },[piles,jumpTo,selectionRequest?.key])
  // selection is still BY ROW IDENTITY, but it resolves through the pile: a
  // notice selected on its own stays selected when a newer one arrives and
  // folds it into a run (the key would otherwise address a row that no
  // longer renders, and the reading pane would silently empty)
  // ⚠ WAS THE LINKED MESSAGE ACTUALLY FOUND? Asked over `all`, NOT over
  // `shown`: the search box filters what is listed, and a jump that lands
  // while a filter is typed must not be reported as a missing message.
  //
  // This list only ever renders once its box has loaded — its callers show
  // "loading…" until then — so "not in `all`" here means NOT IN THE LOADED
  // WINDOW, which is a smaller fact than "absent".
  //
  // ⚠ EVERY BOX ROUTE RETURNS A SLICE, so a retained message outside it is
  // still there: saying it is gone from a window is a claim about the message
  // made from what we happen to hold. With a `lookup` we ask; without one we
  // say only that it is not in this folder.
  const outsideWindow = Boolean(jumpTo)
    && !all.some((m) => keyOf(m) === jumpTo)
  // ⚠ `failed` IS SEPARATE FROM A NULL ROW: "the box does not hold it" and
  // "the question got no answer" are different facts, and only the first is
  // about the message.
  const [ask, setAsk] = useState<
    { asking: boolean; row: MailRow | null; failed: boolean } | null>(null)
  // a deliberate retry: bumping this re-runs the effect. Nothing else does —
  // a failed lookup that retried itself would be a poll on an error path.
  const [retry, setRetry] = useState(0)
  const foundRef = useRef(onFound); foundRef.current = onFound
  const key = jumpKey(jumpTo, jumpSeq)
  useEffect(() => {
    if (!outsideWindow || !jumpTo || !lookup) return
    let live = true
    setAsk({ asking: true, row: null, failed: false })
    // one id, once, only because a reference landed outside the window —
    // never on the poll that keeps the list fresh
    Promise.resolve(lookup(jumpTo))
      .then((m) => {
        if (!live) return
        setAsk({ asking: false, row: m ?? null, failed: false })
        if (m) foundRef.current?.(m)
      })
      .catch(() => {
        if (live) setAsk({ asking: false, row: null, failed: true })
      })
    return () => { live = false }
  }, [outsideWindow, jumpTo, key, lookup, retry])
  // ⚠ THE ANSWER IS MATCHED TO THE QUESTION BY THE ROW'S OWN ID: `lookup` is
  // the caller's, so a row that is not the message asked for is refused.
  // ⚠ EITHER THIS LIST IS ASKING OR ITS OWNER IS — never both, because a list
  // given a `lookup` is never also given an `askState`.
  const lookingUp = outsideWindow
    && ((Boolean(lookup) && (!ask || ask.asking)) || askState === 'asking')
  const lookupFailed = outsideWindow && (Boolean(ask?.failed) || askState === 'failed')
  const foundOutside = ask && !ask.asking && ask.row
    && keyOf(ask.row) === jumpTo ? ask.row : null
  // ⚠ THE THREE OUTCOMES ARE DECIDED BY THE READING PANE'S BRANCH ORDER, not
  // by flags repeating it here: a found message becomes `cur` so the notice
  // never renders, and `lookingUp` is checked before this. This line owns one
  // fact — the reference landed outside the window.
  const jumpMissing = outsideWindow
  const curPile = selId == null ? undefined
    : piles.find((g) => g.some((m) => keyOf(m) === selId))
  // ⚠ A MESSAGE FOUND OUTSIDE THE WINDOW IS STILL THE MESSAGE THEY ASKED
  // FOR. It is not in the list — the list is a window — so it is read from
  // the pane directly rather than pretended into the list, where it would
  // sit in the wrong place in a run of send times.
  const cur = curPile?.[0] ?? (foundOutside ?? undefined)
  const filterByRowTag = (m: MailRow, tag: string) => {
    if (!tagFilter) return
    const next = toggleMailTag(tagFilter.selected, tag)
    // An enabled row tag that hides the open mail explicitly opens its source.
    // Remember before changing filters: the user inbox's selection hook runs
    // against the new tags and must see this choice, rather than the old mail.
    if (next.length > tagFilter.selected.length && cur && !mailMatchesTags(cur.tags, next)) {
      beginOpen('mail-item', `${org ?? refs?.world.org ?? ''}/${keyOf(m)}`)
      setSelId(keyOf(m))
      if (selectOldestUnread && m.id && !m._ask) onOpenMail?.(m.id)
    }
    tagFilter.onChange(next)
  }
  const openedMailId = cur && !cur._ask && selectOldestUnread ? cur.id : null
  useEffect(() => {
    if (openedMailId) onOpenMail?.(openedMailId)
  }, [openedMailId, onOpenMail])
  useOpenCommit('mail-item',`${org ?? refs?.world.org ?? ''}/${keyOf(cur)}`,!!cur,cur)
  // per-mail read (user ruling): a VIEWED unread mail is marked read the
  // moment you click OFF it — select another mail, or leave the list
  const owner = useSurfaceDocument().defaultView ?? window
  useReadOnLeave(JSON.stringify([org ?? refs?.world.org ?? '', !!outgoing]),
    cur && !outgoing ? curPile ?? [cur] : [], onRead, owner)
  const party = partyOf
  // a custom sender renderer owns the whole head identity (it receives the
  // mail too — the org mailbox uses this for "@agent as @org → @recipient")
  const customS = outgoing && sender != null
  // reply from where you read (№11): only for incoming mail whose sender is a
  // plain agent id — @-sentinels (@user/@system/@ext:/@org:/@mcp:) route
  // elsewhere, and slugify guarantees no agent name starts with '@'
  const answerable = (m: MailRow) => canReplyTo ? canReplyTo(m) : !String(party(m) ?? '').startsWith('@')
  const replyable = Boolean(onReply && cur && !outgoing && !cur._ask && answerable(cur))
  // THE ROW'S CONTEXT MENU (contextmenu.tsx, 2026-09-07). One menu for the
  // whole list; the pressed row's entries are built on open. Every entry is
  // something the row or the reading pane already does: select, reply (the
  // pane's box, under the same `replyable` test), mark read (the click-off
  // rule, made explicit), retract (the row's own ✕). Copy text / copy
  // reference are the two new conveniences the proposal named.
  const menu = useContextMenu()
  const rootRef = useRef<HTMLDivElement>(null)
  // "Reply" selects the row and then puts the caret in the reply box once
  // that pane has rendered — the effect runs after the selection commits
  const [replyFocus, setReplyFocus] = useState<string | null>(null)
  useEffect(() => {
    if (!replyFocus || !cur || keyOf(cur) !== replyFocus) return
    setReplyFocus(null)
    rootRef.current?.querySelector<HTMLTextAreaElement>('.mailer-read .mail-reply textarea')
      ?.focus()
  }, [replyFocus, cur])
  const listOrg = org ?? refs?.world.org ?? ''
  const holder = { box: userBox ? 'user' as const : boxOwner ? 'node' as const : 'org' as const, node: boxOwner }
  /** which names are this org's nodes, and which of those are projects (MailListProps.nodeKind) */
  const known = nodeKind ?? (hasAgent ? (id: string) => hasAgent(id) ? (tierOf?.(id) === 'project' ? 'project' as const : 'agent' as const) : undefined : undefined)
  const rowViews = (m: MailRow): MenuItem[] => {
    if (!m.id) return []
    const id = m.id, row = m as { from?: unknown; to?: unknown }
    const peer = isChatMail(row, userBox) ? chatPeerOf(row, userBox, boxOwner) : null
    return mailboxViewEntries({ row: m, holder, here: { ...holder, folder: outgoing ? 'sent' : 'inbox' },
      chat: peer ? { peer, open: () => { viewMailIn('chat', listOrg, id, peer) } } : undefined,
      // `mid`: the mail's id in that place (an org row and its holders' copies differ; mailboxviews.ts)
      view: (side, mid) => {
        if (side.box === 'user') { viewMailIn('classic', listOrg, mid); return }
        if (!refs?.onOpen) return
        const target = resolveRef({ kind: 'mail', org: listOrg, box: side.box, node: side.node, id: mid }, refs.world)
        // the mailbox itself, not the chat the mail-link router picks for the user's mail while the chats are on
        if (target.outcome === 'ready') { askForMailbox(mid); refs.onOpen?.(target) }
      },
      // a listed org row carries no copies: its holders' copies are read when one of their entries is chosen
      lookupCopies: holder.box === 'org' ? () => getMailById(listOrg, 'org', id)
        .then(r => (r.found ? (r.mail as { copies?: { agent: string; id: string }[] } | null)?.copies : undefined) ?? []) : undefined,
      missing: () => toast?.([MAIL_COPY_UNLINKED]),
      // a retired agent's mailbox does not open (the canvas routes only its own nodes) and it has no transcript
      mailbox: known ? { has: name => !!known(name) } : undefined,
      transcript: onFocusAgent ? { has: name => known?.(name) === 'agent',
        open: (name, mid) => { requestTranscriptMail(listOrg, name, mid, m.at ?? undefined); onFocusAgent(name) } } : undefined })
      // an agent's or the org's mailbox only where this list has the route there
      .filter(v => refs?.onOpen || !isMailboxViewLabel(v.label))
  }
  /** AN ORG ROW'S COPIES, read when its menu opens: a listed inbound row does not carry which holders read their copy, and
   *  a reader's transcript entry needs that, as a link to the same mail has it (@coordinator-opus m304bad3acdc4). The menu
   *  is the row's own (not an agent's or an object's under the press) and still the one open. */
  const readOrgCopies = (e: { target: EventTarget | null; currentTarget: Element }, m: MailRow, opened: number | undefined) => {
    const delivered = (m as { _delivered?: unknown })._delivered
    if (opened == null || holder.box !== 'org' || !onFocusAgent || !m.id || Array.isArray((m as { copies?: unknown }).copies)
      || !Array.isArray(delivered) || !delivered.length) return
    if (agentNavElementAt(e.target, e.currentTarget) || objectNavElementAt(e.target, e.currentTarget)) return
    void getMailById(listOrg, 'org', m.id).then(r => {
      const copies = r.found ? (r.mail as { copies?: { read?: unknown }[] } | null)?.copies : undefined
      if (Array.isArray(copies) && copies.some(c => c.read === true)) menu.replace(rowMenu({ ...m, copies } as MailRow), opened)
    }).catch(() => {})
  }
  const rowMenu = (m: MailRow): MenuEntry[] => {
    const isCur = Boolean(cur && keyOf(m) === keyOf(cur))
    const select = () => {
      if (isCur) return
      setSelId(keyOf(m))
    }
    return mailRowMenuEntries(m, {
      selected: isCur,
      open: select,
      close: () => { setSelId(null) },
      reply: onReply && !outgoing && answerable(m)
        ? () => { if (collectReply(m)) { select(); setReplyFocus(keyOf(m)) } } : undefined,
      // The callback reports its own error; only lifecycle callers need the
      // rejection to release their retry latch.
      markRead: onRead ? () => { void Promise.resolve(onRead(m)).catch(() => {}) } : undefined,
      retract: onRetract ? () => onRetract(m) : undefined,
      remove: !outgoing && onDeleteUserMail ? () => onDeleteUserMail(m) : undefined,
      react: onReact && canUserReactToMail(m) ? (emoji, mine) => onReact(m, emoji, mine) : undefined,
      reactMore: onReact && canUserReactToMail(m) ? (rect, doc) => setFullPicker({ m, rect, doc }) : undefined,
      // THE MAIL'S OTHER PLACES (USER 2026-11-28, mailboxviews.ts): View in chat (USER 2026-11-25 m70e86c04946e), the
      // mail's other mailboxes and its agents' transcripts; this list's own folder is where it is shown
      views: rowViews(m),
    }, { el: rootRef.current, org: org ?? refs?.world.org ?? '', lookup, toast, reference: refOf?.(m) ?? null })
  }
  const custom = cur ? renderBody?.(cur) ?? null : null
  const surface = cur && !(curPile && curPile.length > 1) ? eventSurface(cur, profile) : { className: '' }
  // alt+↑/↓ walks the list (user feature 2026-08-17) — but never while an
  // ask card owns the chord: focus inside a credit request steps the grant
  // (asks.tsx preventDefaults), and switching mail mid-answer would unmount
  // the card and lose the draft, so ANY ask-card focus opts out, not just
  // credit ones. tabIndex −1 on the root: clicking a (non-focusable) mail
  // row focuses the nearest tabindex ancestor, so the keydown bubbles here —
  // the same focus routing the ask cards use.
  const onKey = (e: KeyboardEvent<HTMLDivElement>) => {
    if (!e.altKey || e.shiftKey || e.ctrlKey || e.metaKey || (e.key !== 'ArrowUp' && e.key !== 'ArrowDown')) return
    if (e.defaultPrevented) return
    if ((e.target as HTMLElement).closest?.('.askcard')) return
    e.preventDefault()
    // one step = one ROW, so a folded run of notices is one stop, not five
    const list = piles.slice(0, vis).map((g) => g[0]!)
    if (!list.length) return
    const idx = cur ? list.findIndex((m) => keyOf(m) === keyOf(cur)) : -1
    const next = idx < 0 ? 0
      : e.key === 'ArrowDown' ? Math.min(list.length - 1, idx + 1)
        : Math.max(0, idx - 1)
    const m = list[next]!
    if (cur && keyOf(m) === keyOf(cur)) return
    setSelId(keyOf(m))
    // rendered rows mirror list order, so the index addresses the row —
    // no attribute-selector escaping games with the composite fallback key
    e.currentTarget.querySelectorAll('.mailrow')[next]
      ?.scrollIntoView({ block: 'nearest' })
  }
  // ⚠ AN EMPTY WINDOW IS A FACT ABOUT THE FOLDER, NOT ABOUT A MESSAGE — so it
  // cannot stand as the answer to a reference. An explicit jump renders its
  // own outcome below (found, still asking, or absent) even with nothing in
  // the window; with no jump, this is the whole of what there is to say.
  // the next window, then the next page, within 240px of the end: on scroll, and as rows land or the box resizes, so a
  // first page too short to scroll reads on (loadmore.ts useCheckWhenShort; USER 2026-12-04 "check that this isnt broken
  // anywhere else")
  const listBox = useRef<HTMLDivElement>(null)
  const pageOn = (el: HTMLElement) => {
    if (el.clientHeight <= 0 || el.scrollHeight - el.scrollTop - el.clientHeight >= 240) return
    if (vis < piles.length && !paging.current) { paging.current = true; setVis((v) => v + MAIL_WINDOW) }
    else if (vis >= piles.length && hasMore && !loadingMore) onLoadMore?.()
  }
  useCheckWhenShort(listBox, vis < piles.length || hasMore ? `${Math.min(vis, piles.length)}:${piles.length}` : null, pageOn)
  if (!all.length && !jumpTo && !tagFilter) return <div className="dim pad">no mail yet</div>
  // the text filter: inside the tag field when this list has one, else the field
  const filterBox = <input className="mail-filter" placeholder="filter…" value={q}
    onChange={(e) => setQ(e.target.value)} />
  return (
    <CopyFeedback.Provider value={toast}>
    <CollapsibleMailer collapsible={collapsible} listLabel="message list"
      tabIndex={-1} onKeyDown={onKey} rootRef={rootRef}
      // the context-menu key on the focused list opens the selected row's own
      // menu, as on docket and presented lists (panelsteps.ts, symmetry #11)
      onContextMenu={(e) => openSelectedRowMenu(e, '.mailrow')}
      list={
      /* paging is automatic: within a screen of the bottom, the next window
          is already rendered (user ruling 2026-08-04 — reaching the end of a
          list should not then ask you to press something). `vis` only ever
          grows and is guarded against `shown.length`, so it cannot thrash and
          stops once everything is on screen; the `paging` latch keeps ONE
          gesture to ONE window (see above). */
      <div className="mailer-list" ref={listBox} onScroll={(e) => pageOn(e.currentTarget)}>
        {(tagFilter || all.length > 4 || q) && (
          <div className="mail-list-controls">
            {tagFilter ? <MailTagPicker {...tagFilter}>{filterBox}</MailTagPicker> : filterBox}
          </div>
        )}
        {tagFilter?.selected.length&&hiddenUnread&&hiddenUnread.count>0?<button type="button" className="mail-hidden-unread"
          title="Clear tag filters and open the oldest unread mail" onClick={hiddenUnread.onOpen}>({hiddenUnread.count} unread)</button>:null}
        {shown.length === 0 && <div className="dim pad">no matches</div>}
        {/* windowed like the transcript: a long-lived org's folders grow
            without bound and every row is a live DOM node. Newest MAIL_WINDOW
            render; the rest page in on demand. The filter searches the WHOLE
            set (`shown`), not just the window — hunting an old message must
            not depend on how far you have paged. */}
        {piles.slice(0, vis).map((g) => {
          // the run's FIRST member is the row: the list is newest-first, so
          // that is the newest, and the row keeps its place in the ordering
          const m = g[0]!
          const view = typedView(m)
          // ⚠ EACH ROW ENDS AT ITS OWN BOUNDARY, and the caller's renderers
          // for it run INSIDE that boundary (`Rendered`): called here, a
          // throw from one would fail this whole list, and the window with it
          return (
          <MailItemBoundary key={keyOf(m)}>
          <MailRowView m={m} pile={g.length} view={view} hideMailReplyKind={hideMailReplyKind} projectMail={projectMail}
            threadOrg={org ?? refs?.world.org}
            filterTags={tagFilter?.selected} identity={(() => {
              const ref = parseRef(refOf?.(m) ?? '')
              return ref?.kind === 'mail' && ref.box ? { ...ref, box: ref.box } : undefined
            })()}
            onFocusAgent={onFocusAgent} hasAgent={hasAgent} tierOf={tierOf}
            reactions={reactionsOf ? reactionsOf(m) : m.reactions}
            selected={m === cur} outgoing={outgoing}
            flash={Boolean(jumpTo && g.some((x) => keyOf(x) === jumpTo))}
            party={<Rendered render={() => rowParty(m)} />}
            mark={rowMark ? <Rendered render={() => rowMark(m)} /> : undefined}
            onRetract={onRetract} onTag={tagFilter ? tag=>filterByRowTag(m,tag):undefined}
            rowRef={(el) => {
              // a jump aimed at a folded member lands on the row that now
              // carries it, not on nothing
              const target = jumpTo ?? selectionRequest?.id ?? restoreSelectionId ?? (initialSelection ? keyOf(initialSelection) : null)
              const request = jumpTo ? jumpKey(jumpTo, jumpSeq)
                : selectionRequest ? selectionRequest.key : restoreSelectionId ? `restore-selection:${restoreSelectionId}` : 'initial-selection'
              if (el && target && g.some((x) => keyOf(x) === target)
                && scrolledRef.current !== request) {
                scrolledRef.current = request
                centerTranscriptTarget(el.closest<HTMLElement>('.mailer-list'),el)
              }
            }}
            onClick={() => {
              if (cur && keyOf(m) === keyOf(cur)) {
                // toggling the selected row off — reading it counts as read
                setSelId(null)
              } else {
                beginOpen('mail-item',`${org ?? refs?.world.org ?? ''}/${keyOf(m)}`)
                setSelId(keyOf(m))
              }
            }}
            onContextMenu={(e) => { const opened = menu.open(e, () => rowMenu(m)); readOrgCopies(e, m, opened) }} />
          </MailItemBoundary>
          )
        })}
        {piles.length > vis && (
          <div className="dim pad loadolder-status">
            {piles.length - vis} earlier
          </div>)}
      </div>
      }>
      {menu.node}
      {onReact && fullPicker && (
        <EmojiPicker
          anchorRect={fullPicker.rect}
          doc={fullPicker.doc}
          reactions={reactionsOf ? reactionsOf(fullPicker.m) : fullPicker.m.reactions}
          onPick={(emoji, mine) => { setFullPicker(null); onReact(fullPicker.m, emoji, mine) }}
          onClose={() => setFullPicker(null)}
        />
      )}
      <div {...surface} className={"mailer-read " + surface.className}>
        {replyError && <div role="alert">{replyError}</div>}
        {replyTargets.map(m => <div className="mail-reply-target" key={m.id}>
          <span>{m.from}: {String(m.body ?? '').slice(0, 160)}</span>
          <button aria-label="Remove reply target" onClick={() => setReplyTargets(replyTargets.filter(r => r.id !== m.id))}>×</button>
        </div>)}
        {replyTargets.length > 0 && <button className="link" onClick={() => setReplyTargets([])}>Cancel all replies</button>}
        {/* the reading pane ends at its own boundary too, keyed by the message
            it shows: another message opens in it afresh */}
        {cur && (
          <MailItemBoundary pane key={keyOf(cur)}>
          <MailReadPane cur={cur} members={curPile} org={org} refs={refs} hideMailReplyKind={hideMailReplyKind}
            compoundHeader={compoundHeader}
            onFocusAgent={onFocusAgent} hasAgent={hasAgent} tierOf={tierOf}
            mdBase={mdBase} fileHref={fileHref} sender={S} outgoing={outgoing}
            customSender={customS} waitLabel={waitLabel} custom={custom}
            party={displayParty(cur)!}
            onReply={replyable
              ? async (text, attachments, notice, objectTarget, selections) => {
                const targets = replyTargets.length ? replyTargets : selections?.length ? [] : [cur]
                if (replyConversation && targets.some(m => replyConversation(m) !== replyConversation(cur))) { setReplyError('Open a message in the reply targets\' conversation before sending.'); throw Error('A multi-reply needs one conversation') }
                await onReply!(targets[0] ?? cur, text, attachments, notice, targets, objectTarget, selections)
                setReplyTargets(current => current.filter(m => !targets.some(t => t.id === m.id)))
              }
              : undefined}
            onAckJob={onAckJob && !outgoing && cur.queue?.job ? (reply, opts) => onAckJob(cur, reply, opts) : undefined}
            reactions={reactionsOf ? reactionsOf(cur) : cur.reactions}
            onReact={onReact && canUserReactToMail(cur) ? (emoji, mine) => onReact(cur, emoji, mine) : undefined}
            toast={toast} onTag={tagFilter ? tag=>tagFilter.onChange(toggleMailTag(tagFilter.selected,tag)):undefined} />
          </MailItemBoundary>
        )}
        {!cur && (
          <div className="dim pad mailer-none">
            {/* ⚠ A LINK THAT LANDED ON NOTHING MUST SAY SO. Falling through to
                "select a mail to read it" is the silent failure: the panel
                opens, looks perfectly normal, and the reader concludes they
                misclicked. It says nothing ABOUT the message — no sender, no
                subject, no body — because the reason it is not here may be
                that this viewer is not allowed to see it, and an explanation
                that discloses the thing it is refusing is not a refusal. */}
            {lookingUp
              /* the question is in flight: not an answer yet, so not "gone" */
              ? <span className="mailer-nojump looking">
                  Looking for that message…
                </span>
              : lookupFailed
                /* ⚠ A FAILED QUESTION IS NOT A NEGATIVE ANSWER — the message
                   may be there. The retry is deliberate: an error path that
                   retries itself is a storm. */
                ? <span className="mailer-nojump failed">
                    Could not check whether that message is here.{' '}
                    <button type="button" className="mailer-retry"
                      onClick={onAskRetry ?? (() => setRetry((n) => n + 1))}>
                      try again
                    </button>
                  </span>
                : jumpMissing
                  ? <span className="mailer-nojump">
                      That message is not in this folder. It may have been
                      retracted, or it may not be one you can open.
                    </span>
                  : shown.length ? 'select a mail to read it' : ''}
          </div>
        )}
      </div>
    </CollapsibleMailer>
    </CopyFeedback.Provider>
  )
}

function TagChips({tags,onTag,preview=false,filterTags}:{tags?:string[];onTag?:(tag:string)=>void;preview?:boolean;filterTags?:readonly string[]}) {
  const matches=preview&&filterTags
    ? [...new Set(filterTags.map(mailTagKey))].flatMap(key=>tags?.find(tag=>mailTagKey(tag)===key)??[])
    : []
  const matching=new Set(matches.map(mailTagKey))
  const ordered=preview?[...matches,...(tags??[]).filter(tag=>!matching.has(mailTagKey(tag)))]:tags
  const shown=preview?ordered?.slice(0,4):ordered
  const visible=new Set(shown?.map(mailTagKey))
  const hidden=preview?tags?.filter(tag=>!visible.has(mailTagKey(tag)))??[]:[]
  return <>{shown?.map(tag=>{
    const key=mailTagKey(tag),style={'--mail-tag-hue':mailTagHue(key)} as CSSProperties
    return onTag ? <button type="button" className="mail-tag" data-tag-key={key} style={style} key={key}
      title={`Filter by ${tag}`} onClick={e=>{e.stopPropagation();onTag(tag)}}>{tag}</button>
      : <span className="mail-tag" data-tag-key={key} style={style} key={key} title={tag}>{tag}</span>
  })}{hidden.length>0&&<span className="mail-tag mail-tag-more" title={hidden.join(', ')}>(+{hidden.length})</span>}</>
}

// a row's one line: the body's words without its Markdown or rich formatting (plainMd)
const briefLine = (b: string | null | undefined) => plainMd(b).slice(0, 90)

/** ONE MAILBOX ROW — the row every mail list draws, exported so the Attention
 *  view lists an urgent mail or a question with this exact row (user
 *  2026-09-29: "the list elements should each look identical to how they each
 *  look in their respective lists") rather than a lookalike that could drift.
 *  `MailList` renders its rows through it; `pile` is the size of a folded run
 *  of system notices (1 = a single message). */
export function MailRowView({ m, pile = 1, view, selected, outgoing, flash, party, mark,
  onRetract, onClick, onContextMenu, rowRef, onTag, identity, hideMailReplyKind, onFocusAgent, hasAgent, tierOf, projectMail, filterTags, threadOrg, reactions }: {
  /** effective reactions override (defaults to `m.reactions`) */
  reactions?: readonly MailReaction[]
  /** the org whose hub threads this list's rows may lie in: a row in a thread then carries THE thread link
   *  (hubthreadsui.tsx ThreadLink; absent: no label, the row cannot say whose thread it is) */
  threadOrg?: string
  /** a project's own mailbox: chips always take the meta line (MailListProps) */
  projectMail?: boolean
  onFocusAgent?: (id: string) => void
  hasAgent?: (id: string) => boolean
  /** the model card of an agent the queue state names (MailListProps.tierOf) */
  tierOf?: (id: string) => string | null | undefined
  hideMailReplyKind?: boolean
  m: MailRow
  identity?: import('./mailidentity').MailIdentity
  onTag?: (tag:string)=>void
  filterTags?: readonly string[]
  pile?: number
  /** the typed event this row decodes to, or null for plain mail */
  view: EventView | null
  selected: boolean
  outgoing?: boolean
  /** the row a reference just jumped to */
  flash?: boolean
  /** the row's identity, already rendered by the list's sender renderer */
  party: ReactNode
  /** per-row status mark (redteam §9.2) */
  mark?: ReactNode
  onRetract?: (m: MailRow) => void
  onClick: () => void
  onContextMenu?: (e: React.MouseEvent<HTMLDivElement>) => void
  rowRef?: (el: HTMLDivElement | null) => void
}) {
  const isPile = pile > 1
  const reply = recordedMailReply(m, '')
  // A PROJECT MAIL TAKES THREE LINES (user 2026-10-18 14:24Z: "maybe a third
  // row of content per mail item in the list for project mail is
  // necessary?"). Its queue state names an agent, and line 1 cannot hold the
  // sender, a kind chip, that name and the time: the name wrapped letter by
  // letter and the kind chip stretched with it. So a row that shows a queue
  // state moves its chips and that state to a line under the sender, and
  // line 1 is the sender and the time, as in every other mailbox. In a
  // project's own mailbox every row with chips does, so a mail no agent
  // holds yet reads like the rest. Any other row is unchanged.
  const queued = !m._ask && showsQueueState(m.queue)
  const kind = !m._ask && m.kind === 'reaction' ? 'reaction'
    : !m._ask && view && view.event.variant !== 'ordinary.message'
    && view.event.variant !== 'ordinary.request'
    && (view.event.variant !== 'ordinary.notice' || view.family === 'lifecycle')
    && !(hideMailReplyKind && view.event.variant === 'reply.mail') ? view.title : null
  const rowReactions = reactions ?? m.reactions
  const noticeRun = !m._ask && isMailNotice(m) && isPile
  const urgentMail = Boolean(m.urgent)
  const urgent = !m._ask && urgentMail
  // the hub thread the row lies in (4.9.0): org rows carry `_thread`, a project's job rows `extra.org_inbox`
  const inThread = !m._ask && threadOrg ? mailRowThread(m, outgoing) : null
  const metaLine = queued || (Boolean(projectMail) && Boolean(kind || m._ask || noticeRun || urgent || inThread))
  const chips = <>
    {inThread && threadOrg && <ThreadLink org={threadOrg} peer={inThread.peer} name={inThread.name} className="mail-row-thread" />}
    {kind && <span className="event-row-kind">{kind}</span>}
    {m._ask && <span className="askkind">{m.kind ?? 'ask'}</span>}
    {/* Plain notices are unmarked. A folded run keeps its existing
        count so its hidden members remain discoverable. */}
    {noticeRun
      && <span className="noticekind"
        title={`${pile} system notices — open to read them`}>
        {pile} notices</span>}
    {/* the FILLED chip — every other chip in this list is an
        outline, so filled is the one step up the vocabulary that
        was still unused. Its tooltip carries the sender's reason,
        which is the whole point of requiring one: the user judges
        the interruption instead of just receiving it. */}
    {urgentMail
      && <span className="urgentkind" title={m.urgent_reason
        ? `urgent — ${m.urgent_reason}` : 'urgent'}>urgent</span>}
  </>
  return (
    <div ref={rowRef} {...(identity && !m._ask ? mailTooltipProps(identity) : {})} title={!m._ask ? mailTitle(m) : undefined}
      className={'mailrow' + (view ? ' event-row event-' + view.family : '') + (selected ? ' on' : '') + (m._wait ? ' unread' : '')
        /* request mails wear the askcard's accent family in the list
           (user spec 2026-08-06); resolved asks keep a quiet edge */
        + (m._ask ? (m._ask.status === 'open' || m._ask.status === 'pending'
          ? ' ask' : ' ask askdone') : '')
        /* passive notices (orgtree_send_notice) stand apart too — but
           quietly: a dashed neutral edge, never the ask accent */
        + (!m._ask && isMailNotice(m) ? ' notice' : '')
        /* …and a SYSTEM notice shrinks to a single line (user,
           2026-08-28). ⚠ The `from` test is what keeps this off an
           AGENT's notice, which stays full height: the user asked only
           for the machine's own chatter to be de-emphasised, and in a
           node mailbox agent-to-agent notices are the common case.
           This is a DIFFERENT predicate from the read-on-arrival rule,
           which is every notice whatever its source — the two must not
           be collapsed into one test. */
        + (isSystemNotice(m) ? ' sysnotice' : '')
        /* a FOLDED RUN of them is that same row carrying a count — see
           pileNotices. No new edge, no new tint: this is meant to read
           as more of the one-line system row, not as a new species.
           (`notepile`, not `pile` — `.pile-*` is the retired-sibling
           stack on the canvas and the two share nothing.) */
        + (isPile ? ' notepile' : '')
        + (urgentMail ? ' urgent-mail' : '')
        /* D-169: urgent mail sits at the TOP of that same ladder — one
           notch above an open ask on the one axis this list already
           uses (edge + tint + chip), not a new colour. It does NOT
           pulse: the user asked the INBOX to pulse and the ROW to be
           pronounced, and two pulsing rows would read as an alarm
           where two strong rows still read as a list. */
        + (!m._ask && hasMailAttention(m) ? ' urgent' : '')
        /* …and it FLASHES on the same test it scrolls on: a jump at a
           folded member must not scroll to a row that then sits there
           unmarked */
        + (flash ? ' jflash' : '')
        + (m.kind === 'reaction' ? ' mailrow-reaction' : '')
        + (queued || projectMail ? ' project-mail' : '')}
      onClick={onClick}
      onContextMenu={onContextMenu}>
      <div className="l1">
        {/* the row's identity. ⚠ It is a CLICK TARGET inside a row that
            is itself a click target (selection): every name renderer
            that navigates must stop the bubble, or focusing an agent
            would also select — or deselect — the mail you clicked from.
            `AgentName` does that itself; `SenderChip` was made to. */}
        <span className="mfrom">
          {outgoing ? '→ ' : ''}{party}
        </span>
        {!metaLine && chips}
        {mark}
        {!m._ask && m.dnd_held && <span className="dnd-mail-state">held (do not disturb)</span>}
        {!m._ask && m.dnd_read && <span className="dnd-mail-state">read</span>}
        <ListAge at={m.at} />
        {m._wait && m.id && onRetract && (
          <button className="chip-x" title="retract (undelivered)"
            onClick={(e) => { e.stopPropagation(); onRetract(m) }}>
            <CloseIcon fontSize="inherit" /></button>)}
      </div>
      {metaLine && <div className="lmeta">
        {chips}
        {queued && <QueueChip q={m.queue!} onFocusAgent={onFocusAgent} hasAgent={hasAgent} tierOf={tierOf} />}
      </div>}
      {/* the preview line is what makes a row two lines tall, so a
          SYSTEM notice simply does not render one (user, 2026-08-28:
          "much narrower in height"). Not hidden in CSS — not built:
          a long-lived org's mailbox carries a lot of these, and a
          display:none preview is a DOM node per row that nobody can
          ever see. The body is still one click away in the reading
          pane, and the `l1` header keeps the row identifiable. */}
      {!isSystemNotice(m)
        && <div className={'l2'+((m.tags?.length??0)>1?' mail-tags-wrap':'')}
          title={filterTags?.length ? m.tags?.join(', ') : undefined}>
          <TagChips tags={m.tags} onTag={onTag} preview filterTags={filterTags}/>
          <span className="mail-preview-text">{reply && <span className="dim" title={[reply.from, reply.at && fmtFull(reply.at), reply.gist].filter(Boolean).join(' · ')}>
            ↩ {briefLine(reply.gist || 'original unavailable')} · </span>}
          {/* a forward says its note or what it forwards, never the frame its agent reads (forwardmail.ts) */}
          {briefLine(forwardBrief(m) ?? (view ? noticeSummary(view.event, m.from) : (m.kind === 'feed' && feedDigestBrief(m.body)) || m.body))}</span></div>}
      {!m._ask && rowReactions && rowReactions.length > 0 && (
        <div className="mail-row-reactions">
          <ReactionBar reactions={rowReactions} compact readonly />
        </div>
      )}
    </div>
  )
}

/** ONE MESSAGE'S READING PANE — what every mailbox shows for the selected
 *  row, exported for the Attention view's body for an urgent mail or a
 *  question (user 2026-09-29: "the bodies should look identical to how they
 *  look in their respective details"). It renders INSIDE the host's
 *  `.mailer-read`; `MailList` itself draws its pane through it. `onReply` is
 *  passed only when this message may be replied to from here. */
export function MailReadPane({ cur, members, org, refs, mdBase, fileHref, sender, party,
  outgoing, customSender, waitLabel, custom, onReply, onAckJob, reactions, onReact, toast, onTag, hideMailReplyKind, onFocusAgent, hasAgent, tierOf, compoundHeader }: {
  /** effective reactions override (defaults to `cur.reactions`) */
  reactions?: readonly MailReaction[]
  compoundHeader?: boolean
  onFocusAgent?: (id: string) => void
  hasAgent?: (id: string) => boolean
  /** the model card of an agent the queue state names (MailListProps.tierOf) */
  tierOf?: (id: string) => string | null | undefined
  hideMailReplyKind?: boolean
  cur: MailRow
  onTag?: (tag:string)=>void
  /** a folded run of system notices, newest first; one entry = no run */
  members?: MailRow[]
  org?: string
  refs?: { world: RefWorld; onOpen?: (r: ResolvedRef) => void }
  mdBase?: (m: MailRow) => string
  fileHref?: (path: string, m: MailRow) => string
  sender: (id: string, m: MailRow) => ReactNode
  /** the displayed party of `cur` (the event actor, else the sender) */
  party: string
  outgoing?: boolean
  /** the sender renderer owns the whole head identity (the org mailbox) */
  customSender?: boolean
  waitLabel?: ReactNode
  /** a caller-supplied body that replaces the message AND the reply box
   *  (asks: the response form IS the body) */
  custom?: ReactNode | null
  onReply?: (text: string, attachments?: string[], notice?: boolean, objectTarget?: ReplyTarget, selections?: SelectionTarget[]) => Promise<unknown> | void
  /** acknowledge this mail as a job the project's queue handed the user (the user's inbox) */
  onAckJob?: (reply?: string, opts?: { attachments?: string[]; notice?: boolean; objectTarget?: ReplyTarget }) => Promise<unknown>
  /** toggle an emoji reaction on this message (omitted on read-only mailboxes such as Org Mailbox and Agent Inspector) */
  onReact?: (emoji: string, currentlyMine: boolean) => void
  toast?: ToastFn
}) {
  const profile = 'operator'
  const typed = (m: MailRow) => {
    const result = decodeEventRow(m, profile)
    return result.kind === 'known' ? projectEvent(result.event, m.from) : null
  }
  const S = sender
  const messageContent = (m: MailRow, standalone = false) =>
    <MailMessageBody m={m} standalone={standalone} org={org} refs={refs} mdBase={mdBase} sender={S} fileHref={fileHref} />
  const run = members && members.length > 1 ? members : null
  const [pickerAnchor, setPickerAnchor] = useState<HTMLElement | null>(null)
  const effectiveReactions = reactions ?? cur.reactions
  const canReact = Boolean(onReact && !run && !custom && canUserReactToMail(cur))
  const metadata = <>
    <span className="dim">{run ? `${run.length} notices` : typed(cur) ? null : cur.kind === 'request' ? 'message' : cur.kind}</span>
    {cur.urgent && <span className="urgentkind">urgent</span>}
    <TagChips tags={cur.tags} onTag={onTag}/>
    {cur.relationship && <span className="dim">{cur.relationship}</span>}
    {!cur._ask && cur.queue && <QueueChip q={cur.queue} onFocusAgent={onFocusAgent} hasAgent={hasAgent} tierOf={tierOf} />}
    {!cur._ask && cur.queue?.job && <span className="queuekind job-kind"
      title={`a job project ${cur.queue.job.name}'s mail queue handed to this mailbox`}>project job · {cur.queue.job.name}</span>}
    <span className="dim">{fmtFull(cur.at)}</span>
    {cur._wait && <span className="wait">{waitLabel}</span>}
  </>
  return (
    <>
      <MentionLanding org={org ?? refs?.world.org ?? ''} kind="mail" id={cur.id} refs={refs} />
      <div className={'mailer-head event-head' + (compoundHeader ? ' compound-header' : '')}>
        {!run && <EventCard part="header" row={cur} profile={profile}
          hideKind={hideMailReplyKind && typed(cur)?.event.variant === 'reply.mail'}
          org={org ?? refs?.world.org ?? ""} world={refs?.world} onOpen={refs?.onOpen} actor={id => S(id, cur)} />}
        {outgoing && !customSender && <span className="dim">to</span>}
        {(outgoing || !typed(cur)) && (customSender ? S(party, cur) : <span className="event-actor">{S(party, cur)}</span>)}
        {compoundHeader ? <span className="mail-head-meta">{metadata}</span> : metadata}
      </div>
      {/* D-169: WHY you are being interrupted, in the sender's own
          words, on its own line above the mail. The reason exists to be
          READ — an urgent flag whose justification were merely stored
          would be a tax on the sender and no check at all, whereas one
          shown here makes the claim accountable to the person whose
          attention it took. */}
      {cur.urgent && cur.urgent_reason && (
        <div className="urgent-why">{cur.urgent_reason}</div>
      )}
      {/* A FOLDED RUN OPENS AS THE LIST OF WHAT IT FOLDED (user,
          2026-08-28: "display them in a list in the full mail view to
          the right"), modelled on the block an agent gets on its next
          turn — supervisor._envelope's `[ORG NOTICES — n change(s)]`,
          which the user named as the thing to copy. Same shape as that
          block: one line per notice, `at` then text, OLDEST FIRST, so a
          run reads forward like the log it is. The list itself is
          newest-first and stays that way; this is a different axis.
          ⚠ Nothing is summarised or elided — every folded entry's whole
          body is here. The row is a shorter way IN, not a shorter
          version OF. */}
      {custom
        ? <div className="mailer-body">{custom}</div>
        : run
          ? <div className="mailer-body notepile">
              {run.slice().reverse().map((n, i) => (
                <div className="notepile-row" key={n.id ?? i}>
                  <span className="notepile-at">{fmtShort(n.at)}</span>
                  {/* a folded notice is a body like any other — a
                      reference written in one is followed the same way */}
                  {messageContent(n, true)}
                </div>
              ))}
            </div>
          : messageContent(cur)}
      <MailAttachments m={cur} fileHref={fileHref} />
      {!run && !custom && ((effectiveReactions && effectiveReactions.length > 0) || canReact) && (
        <div className="mail-read-reactions">
          <ReactionBar
            reactions={effectiveReactions}
            readonly={!canReact}
            showAdd={canReact}
            onToggle={canReact ? onReact : undefined}
            onAddClick={canReact ? el => setPickerAnchor(prev => prev === el ? null : el) : undefined}
          />
          {canReact && onReact && (
            <ReactionPicker
              anchor={pickerAnchor}
              reactions={effectiveReactions}
              onPick={(emoji, mine) => { setPickerAnchor(null); onReact(emoji, mine) }}
              onClose={() => setPickerAnchor(null)}
            />
          )}
        </div>
      )}
      {/* a job the project's queue handed the user (ACK mode): acknowledged here, in place of the
          reply box until it is; once acknowledged it says so and the reply box returns */}
      {onAckJob && needsAck(cur.queue?.job) && <JobAckPane job={cur.queue!.job!} onAck={onAckJob}
        target={outgoing ? cur.to : cur.from} slug={org ?? refs?.world.org} toast={toast} />}
      {onReply && !(onAckJob && needsAck(cur.queue?.job) && !cur.queue!.job!.acked_at) && (
        /* ⚠ `org ?? refs?.world.org` — THE SAME RESOLUTION THE HEAD USES
           (above, and the body's `imgBase`). `org` is an OPTIONAL prop, and
           the user's own inbox — the one MailList in the app that supplies
           `onReply`, so the only one that ever renders this box — omits it
           and passes `refs` instead. Read as bare `org` this handed the
           composer `undefined`, which is exactly what `attachable` gates on,
           so the user's paperclip was permanently grey (reported
           2026-09-17). NOT `?? ''` like the head: an absent org must stay
           ABSENT so the composer degrades the way its `slug?:` contract says. */
        <MailReplyBox target={outgoing ? cur.to : cur.from} slug={org ?? refs?.world.org} toast={toast} objectActions
          onSend={(text, attachments, notice, _broadcast, objectTarget, selections) => onReply(text, attachments, notice, objectTarget, selections)} />
      )}
    </>
  )
}

/** ONE MAIL'S BODY: what it answers, then its text or its typed card. The
 *  reading pane draws every message through this, and so does a chat bubble of
 *  the user's mailbox (dm/DmPanel.tsx), so a mail reads the same in both.
 *  `standalone` draws a typed mail as its whole card, header included, and
 *  gives a plain notice its passive edge; without it only the body is drawn,
 *  for a host that shows the header itself. */
export function MailMessageBody({ m, standalone = false, org, refs, mdBase, sender, locateMail, describeMail, context = true, fileHref }: {
  m: MailRow
  standalone?: boolean
  org?: string
  refs?: { world: RefWorld; onOpen?: (r: ResolvedRef) => void }
  mdBase?: (m: MailRow) => string
  /** where a file of this mail is read from: the forwarded cards draw their own files (MailForwardCards) */
  fileHref?: (path: string, m: MailRow) => string
  sender: (id: string, m: MailRow) => ReactNode
  /** the surface shows the quoted mail itself (the chats): see MailReplyPreview */
  locateMail?: LocateMail
  /** what a quoted mail the surface holds is about, when the quote's own text is empty (see MailReplyPreview) */
  describeMail?: (id: string) => string
  /** false: no "Context" fold under a typed mail (the chats, whose quote card already says what is answered) */
  context?: boolean
}) {
  const profile = 'operator'
  const forward = mailForward(m)
  const world = worldOfMail(refs?.world, m)
  // A FORWARD is its messages as cards, then the user's note (USER 2026-11-29 mb59e62f8fe56). Its `body` is the
  // whole text the receiving agent reads, frame included: that text is for the agent and for an older window.
  if (forward) return <>
    <MailForwardCards m={m} org={org ?? refs?.world.org ?? ''} refs={refs} mdBase={mdBase} sender={sender} fileHref={fileHref} locateMail={locateMail} />
    {forward.note.trim() !== '' && <RefMdBody className="mailer-body md mail-forward-note" html={md(forward.note, mdBase?.(m) || undefined)}
      world={world} onOpen={refs?.onOpen} />}
  </>
  const decoded = decodeEventRow(m, profile)
  // A message that is only files has no text line (attachonly.ts). A plain message's card is its body alone, so
  // nothing of it is drawn; any other card drops its empty body itself and keeps the rest (a reply's context).
  const filesOnly = (decoded.kind === 'legacy' && attachmentOnlyBody(m.body, m.attachments))
    || (decoded.kind === 'known' && decoded.event.variant.startsWith('ordinary.')
      && attachmentOnlyBody((decoded.event as { body?: unknown }).body, m.attachments))
  return <>
    <MailReplyPreview row={m} org={org ?? refs?.world.org ?? ''} world={refs?.world} onOpen={refs?.onOpen} locateMail={locateMail} describeMail={describeMail} />
    <ReplySelectionSurface source={{org:org ?? refs?.world.org ?? '',target:{kind:'mail',org:org ?? refs?.world.org ?? '',id:m.id ?? ''},part:{part:'mail.body'},text:m.body,sender:m.from}}>
    {filesOnly ? null : decoded.kind === 'legacy'
    ? <RefMdBody className={'mailer-body md' + (standalone && isMailNotice(m) ? ' event-notice' : '')} html={md(m.body, mdBase?.(m) || undefined)}
        world={world} onOpen={refs?.onOpen} />
    : <div className="mailer-body"><EventCard part={standalone ? undefined : "body"} row={m} profile={profile} context={context}
        org={org ?? refs?.world.org ?? ''} imgBase={mdBase?.(m) || undefined}
        world={world} onOpen={refs?.onOpen} actor={id => sender(id, m)} /></div>}
    </ReplySelectionSurface>
  </>
}

/** THE MESSAGES A MAIL FORWARDS, one framed card each (USER 2026-11-29 14:39:28Z mb59e62f8fe56): who wrote it, when,
 *  its whole text and its files. The frame is the reply quote's (`ReplyPreviewFrame`), so a forwarded message
 *  and a quoted one read as the same kind of thing. The card is the way back: a click shows the original where
 *  it is, in this chat or its own. The copy does not depend on the original; when that is gone the card says so.
 *  A reference the original was about (`refs`: a ticket, a presentation) is written under its text, where the
 *  text renderer makes it the live chip every reference is (USER m350d24bf7543, point 7). Drawn by
 *  `MailMessageBody`, so the chats and the classic mailbox show the same card. */
function MailForwardCards({ m, org, refs, mdBase, sender, fileHref, locateMail }: {
  m: MailRow; org: string
  refs?: { world: RefWorld; onOpen?: (r: ResolvedRef) => void }
  mdBase?: (m: MailRow) => string
  sender: (id: string, m: MailRow) => ReactNode
  fileHref?: (path: string, m: MailRow) => string
  locateMail?: LocateMail
}) {
  const forward = mailForward(m)
  if (!forward) return null
  const world: RefWorld = refs?.world ?? { org, handles: new Set() }
  const onOpen = refs?.onOpen
  return <div className="mail-forward" role="group" aria-label={forward.items.length === 1 ? 'Forwarded message' : `${forward.items.length} forwarded messages`}>
    {forward.items.map((it, i) => {
      const files = forwardedFiles(m, i)
      // a question is no mail: it is found only where its card is on screen
      const target = it.id && !it.id.startsWith('ask:') ? resolveRef({ kind: 'mail', org, box: 'user', id: it.id }, world) : null
      const elsewhere = target?.outcome === 'ready' && onOpen ? () => onOpen(target) : undefined
      const activate = (it.id && locateMail ? locateMail(it.id, it.from, elsewhere) : null) ?? elsewhere
      const gone = !activate && target?.outcome === 'absent'
      const text = it.text + (it.refs?.length ? `${it.text.trim() ? '\n\n' : ''}${it.refs.join(' ')}` : '')
      return <ReplyPreviewFrame key={`${it.id}:${i}`} label="Forwarded message" onActivate={activate}
        actionTitle={activate ? 'Show the original message' : undefined}
        unavailable={gone ? 'The original is no longer in your mailbox; this is its copy.' : undefined}
        action={<>
          <ForwardIcon fontSize="inherit" aria-hidden="true" />
          <span className="mail-forward-head" data-forward-of={it.id}>{it.label ?? 'Forwarded'} from {sender(it.from, m)}
            {it.to && it.to !== USER && it.to !== 'user' ? <> to {sender(it.to, m)}</> : null}
            {it.at ? <> · <time dateTime={it.at}>{fmtFull(it.at)}</time></> : null}</span>
        </>}>
        {/* its own writer, not whoever forwarded it, and not the hub that carried the forward: that says only where the
            forwarder is. In mail from outside a writer without an address is unknown. */}
        {text.trim() !== '' && <RefMdBody className="mail-forward-text md" html={md(text, mdBase?.(m) || undefined)}
          world={worldWrittenBy(refs?.world, { from: !m._ours && /^@(net|org):/i.test(m.from) && !/^@(net|org):/i.test(it.from) ? '@net:' : it.from })} onOpen={onOpen} />}
        {files.length > 0 && <MailAttachments m={{ ...m, forward: undefined, attachments: files }} fileHref={fileHref} />}
        {(it.missing?.length ?? 0) > 0 && <span className="dim mail-forward-missing">
          {it.missing!.length === 1 ? `${it.missing![0]} was no longer available and was not forwarded.`
            : `${it.missing!.length} files were no longer available and were not forwarded: ${it.missing!.join(', ')}.`}</span>}
      </ReplyPreviewFrame>
    })}
  </div>
}

/** ONE MAIL'S FILES, as the reading pane has always shown them: a video or
 *  audio file as its player, an image viewable in place, any other file as a
 *  download chip, and one whose path cannot be reached as a plain chip. Shared
 *  with the chat bubbles of the user's mailbox. Nothing without files. */
export function MailAttachments({ m, fileHref, transfer, viewAction }: {
  m: MailRow
  fileHref?: (path: string, m: MailRow) => string
  /** the viewer's extra button for a picture (the chats: Sketch on it / Edit sketch, docs/sketches.md) */
  viewAction?: (href: string, name: string) => LightboxAction
  /** THE MESSAGE'S TRANSFER (Hubchat's attachment progress, USER 2026-11-25 m1454b39b8fd0): each
   *  unfinished file shows its progress and state, over a picture and on a file card */
  transfer?: MailTransfer
}) {
  // the files of a forwarded message are drawn in its card (MailForwardCards); what is left is the mail's own
  const own = ownFiles(m)
  if (!own.length) return null
  return (
    <div className="attach-row">
      {/* extern-shaped attachments may lack `path` — a download
          link would point at "undefined"; show a plain chip.
          Images render viewable in place (user spec 2026-08-25). */}
      {own.map((a) => {
        const href = (a.path && fileHref?.(a.path, m)) || ''
        const name = a.name ?? a.path ?? 'file'
        const moving = fileTransferView(transfer, name)
        if (!moving) return attachmentCard(a, href, name, viewAction)
        const progress = <span className="att-progress">
          <progress aria-label={`${name} confirmed bytes`} max={moving.total ?? 1} value={moving.total == null ? undefined : moving.confirmed} />
          <small className={moving.state === 'failed' ? 'err' : undefined}>{moving.label}</small>
        </span>
        // a picture carries it over its own lower edge (its caption, name and download stay clear);
        // any other file, under its card
        const pic = !!href && !mediaFormat(name) && isImg(name)
        return <span key={a.path ?? a.name} className={'attach-transfer' + (pic ? ' pic' : '')}
          data-transfer-file={name} data-transfer-state={moving.state}>
          {pic ? <AttachThumb href={href} name={name} overlay={progress} viewAction={viewAction ? () => viewAction(href, name) : undefined}
              meta={a.bytes != null ? `${Math.round(a.bytes / 1024)} KB` : undefined} />
            : <>{attachmentCard(a, href, name, viewAction)}{progress}</>}
        </span>
      })}
    </div>
  )
}

function attachmentCard(a: NonNullable<MailRow['attachments']>[number], href: string, name: string,
  viewAction?: (href: string, name: string) => LightboxAction, why?: string): ReactNode {
  if (why === undefined && isInviteFile(name, a.bytes, href))
    return <InviteCard key={a.path} href={href} name={name} fallback={note => attachmentCard(a, href, name, viewAction, note ?? '')} />
  return href && mediaFormat(name)
    ? <MediaCard key={a.path} href={href} name={name} bytes={a.bytes} />
    : href && isImg(name)
    ? <AttachThumb key={a.path} href={href} name={name} viewAction={viewAction ? () => viewAction(href, name) : undefined}
        meta={a.bytes != null ? `${Math.round(a.bytes / 1024)} KB` : undefined} />
    : href
      ? <a key={a.path} className="attach-chip" title="download"
          href={href} download={a.name}>
          <DownloadIcon fontSize="inherit" /> {a.name}
          <span className="dim"> {a.bytes != null ? `${Math.round(a.bytes / 1024)} KB` : ''}{why && ` · ${why}`}</span></a>
      : <span key={a.path ?? a.name} className="attach-chip">
          <FileIcon fontSize="inherit" /> {a.name}</span>
}

/** №11: inline mail reply box — textarea + reply button.
 *  Shared between the mailbox reader (mail.tsx), the presented documents
 *  viewer (gallery.tsx) and the docket's own item reply (docket.tsx) —
 *  ONE composer, THREE contextual reply areas (allow-attachments-in-
 *  contextual-reply-composers).
 *
 *  Attachments upload through the SAME `uploadFile` a node's own desk
 *  composer uses (desk.tsx's `attach()`), landing in `target`'s scratch
 *  folder — `target` already names that node in every caller (it is what
 *  the reply prose already says "reply to X…" about), so no new node-id
 *  prop is needed beyond `slug`, which callers did not previously have to
 *  pass because nothing here touched the API layer directly. */
type FailedSelectionReply = {
  id: number; key: string; target?: string; error: string
  draft: string; selections: SelectionDraft[]
  attached: { name: string; path: string; bytes: number }[]
  object: ComposerObject | null
}

/** A sketch request's object URLs go with it. */
function revokeSketch(r: SketchRequest | undefined): void {
  if (r?.mode === 'over') URL.revokeObjectURL(r.url)
  if (r?.mode === 'edit' && r.picture) URL.revokeObjectURL(r.picture.url)
}

export interface RestoreComposerPayload {
  text: string
  attached: { name: string; path: string; bytes: number }[]
  /** Unsend overwrites any existing draft, replies, notice toggle and staging. */
  overwrite?: boolean
  object?: ComposerObject | null
  selections?: SelectionDraft[]
  notice?: boolean
}

export function MailReplyBox({ target, slug, onSend, placeholder, sendDisabled = false, objectActions = false, selectionActions = false,
  canObjectReply, onObjectReply, stageObjectRef,
  toast, broadcast, sendLabel = 'reply', sendTitle, below, desk, draftKey, quietSent = false, history, escapeRemovesFile = false,
  transcriptTexts, attachRef, restoreRef, emptyRef, sketch, onUnsendLast }: {
  target?: string
  /** required to actually upload anything — omit it and the attach button
   *  stays disabled, the same graceful-degradation shape as `sendDisabled`. */
  slug?: string
  /** `notice` is true only for a send the user ARMED as a passive notice; the
   *  host decides what that means on its own wire and the server decides
   *  whether it is possible at all (see the toggle's comment below). */
  onSend: (text: string, attachments?: string[], notice?: boolean, broadcast?: boolean, objectTarget?: ReplyTarget, selections?: SelectionTarget[],
    attached?: { name: string; path: string; bytes: number }[],
    draftMeta?: { object: ComposerObject | null; selections: SelectionDraft[] }) => void | Promise<unknown>
  /** Enable a mail reader's actions outside a desk too. Contextual readers
   * embedded in desks automatically own their nearer reply box. */
  objectActions?: boolean
  selectionActions?: boolean
  /** Optional host filter/redirect for right-click Reply on an object inside this
   *  surface (e.g. routing presentation replies in a project chat to the presenting agent). */
  canObjectReply?: (target: ComposerObject) => boolean
  onObjectReply?: (target: ComposerObject) => boolean
  /** Imperative seam to stage an object reply into a mounted box (e.g. Reply on a
   *  project presentation opening an already-open chat with the presenting agent). */
  stageObjectRef?: MutableRefObject<((target: ComposerObject) => void) | null>
  placeholder?: string
  /** Keep the draft editable while its selected recipient is unavailable. */
  sendDisabled?: boolean
  toast?: ToastFn
  /** Present only for a project presentation reader. */
  /** `inbox`: the box otherwise writes to the project's own inbox (a project's
   *  chat), so the button reads as the project desk's does. `onArmed` hears
   *  the toggle. */
  broadcast?: { project: string; members: number; inbox?: boolean; onArmed?: (armed: boolean) => void }
  /** the send button's words and tooltip when sending does more than reply (an ack job: reply & acknowledge) */
  sendLabel?: string
  sendTitle?: string
  /** a row under the box, right-aligned (the ack job's "Acknowledge without reply") */
  below?: ReactNode
  /** THE DESK'S MESSAGE BOX, not a look-alike (USER 2026-11-24 m15c78be3a1db:
   *  "the effort, send, fast, and other buttons should look the same as the
   *  agent messagebox on the desk; be styled the same and laid out the same").
   *  With `desk` the box is drawn with the desk composer's own classes and
   *  order (canvas/desk.tsx: `.cc-composer` > `.cc-btnstack`, the text,
   *  `.cc-controls` > `.cc-fast-row` over `.cc-primary-row` ending in the round
   *  `.cc-send`), so every rule that styles the desk's box styles this one.
   *  `fast` and `primary` are the recipient's own controls for the two rows
   *  (the urgent option and fast mode; effort); `armed` is an extra state
   *  class (`urgent-armed`). The text grows as the desk's does. */
  desk?: { fast?: ReactNode; primary?: ReactNode; armed?: string }
  /** keep the typed text and the attached files under this key for the app
   *  session (composerdrafts.ts): they are there again when a box with the
   *  same key mounts. Sending clears them. */
  draftKey?: string
  /** UP / DOWN RECALL, the desk composer's own (composerhistorynav.ts, USER
   *  2026-11-24 m98937d56f70c): the history of what was sent to this agent,
   *  the same store its desk's box walks and records into, with the desk's
   *  rules (the top or bottom row only, the draft set aside and put back). */
  history?: { slug: string; id: string }
  /** THE HOST'S HANDLES (the chats, USER 2026-11-25 m1454b39b8fd0): `attachRef` takes a file
   *  dropped on the host's chat into this box, by the rules a pasted file follows (null while
   *  the box cannot attach); `restoreRef` puts a discarded message back (merge) or an unsent
   *  message back (overwrite, USER 2026-12-06 mee0ddfbe8aa9). */
  attachRef?: MutableRefObject<((file: File) => void) | null>
  restoreRef?: MutableRefObject<((sent: RestoreComposerPayload) => void) | null>
  /** returns true while the box is writable and completely empty (for panel-level Ctrl/Cmd+Z unsend) */
  emptyRef?: MutableRefObject<(() => boolean) | null>
  /** nothing under the box: no "sending", "sent to …" or "not sent" line (the
   *  chats, USER 2026-11-24 mafab49c9aaf0, m0afe266f60e9 "remove all the text
   *  that appears down under the messagebox"). The host says a refused send
   *  its own way (the chats: the app's toast); the text is back in the box. */
  quietSent?: boolean
  /** Escape takes the file added last out of the box, one a press, before it means anything else to
   *  the surface around the box (the user's chats: USER 2026-11-24 m63824e37d3d6 "esc while an
   *  attachment is in the messagebox should remove it rather than close the chat window") */
  escapeRemovesFile?: boolean
  /** the conversation this box writes into, oldest text first: what it mentions ranks first in the @
   *  menu, newest mention first, as a desk's transcript does (the user's chats, USER 2026-11-24
   *  mf13638fa83f8). Read when the menu opens. */
  transcriptTexts?: () => Iterable<string>
  /** SKETCHES (the chats panel, docs/sketches.md): the paperclip folds out "Attach files" and "New Sketch", every picture
   *  attached here gets the pencil, and the host is handed the opener for a picture in its conversation ("Sketch on
   *  it" / "Edit sketch"). The png is uploaded like any attached file; its pin notes travel inside it, not in the text. */
  sketch?: MutableRefObject<SketchOpener | null>
  /** Ctrl+Z (Cmd+Z on macOS) in an empty box: return true if an unsend was started (consumes the key). */
  onUnsendLast?: () => boolean
}) {
  const initialDraft = draftKey ? readComposerDraft(draftKey) : null
  const [draft, setDraft] = useState(() => initialDraft?.text ?? '')
  const taRef = useRef<HTMLTextAreaElement | null>(null)
  const mentionCandidates = useOrgMentionCandidates(slug)
  const mentions = useAgentMentions({
    value: draft,
    onChange: value => { currentDraft.current.draft = value; setDraft(value) },
    inputRef: taRef,
    candidates: mentionCandidates,
    disabled: sendDisabled,
    transcriptTexts,
    org: slug,
    // the recipient's threads lead the @thread: and # lists: a hub contact's own, or the ones an agent handles
    writingTo: target,
  })
  const [selections, setSelections] = useState<SelectionDraft[]>(() => initialDraft?.selections ?? [])
  const selectionRef=useRef(selections); selectionRef.current=selections
  const composerKey=`${slug}/${target}`
  const currentComposerKey=useRef(composerKey); currentComposerKey.current=composerKey
  const prevComposerKey=useRef(composerKey)
  const [failedSelectionDrafts, setFailedSelectionDrafts] = useState<FailedSelectionReply[]>([])
  const [objectReply, setObjectReply] = useState<ComposerObject | null>(() => initialDraft?.object ?? null)
  // PER-COMPOSER, never shared and never persisted across unrelated boxes (user 2026-09-17);
  // restores when a keyed chat draft carried a notice toggle (e.g. Unsend across chat switches).
  const [noticeArmed, setNoticeArmed] = useState(() => Boolean(initialDraft?.notice))
  useEffect(() => {
    if (prevComposerKey.current === composerKey) return
    prevComposerKey.current = composerKey
    selectionRef.current = []
    setSelections([])
    setObjectReply(null)
    setNoticeArmed(false)
  }, [composerKey])
  useSelectionComposer(taRef, { key:`${slug}/${target}`, disabled:sendDisabled || !target || !slug || !(objectActions || selectionActions),
    stage: selection => {
      try { const next=appendSelection(selectionRef.current,selection); selectionRef.current=next; setSelections(next); taRef.current?.focus({preventScroll:true}) }
      catch (error) { toast?.([error instanceof Error ? error.message : String(error)]) }
    } })
  useObjectComposer(taRef, { key: `${slug}/${target}`, mention: mentions.captureMention, down: mentions.noteRightClickDown,
    disabled: sendDisabled || !target || !slug,
    canReply: canObjectReply,
    reply: value => {
      if (onObjectReply?.(value)) return
      currentDraft.current.object = value
      setObjectReply(value); taRef.current?.focus({ preventScroll: true })
    } }, objectActions ? 'mail' : 'nested')
  const enterKey = useComposerEnter()
  // what happened to the last send, said in the box: `sending` from the click,
  // `sent` once the server accepted it, `failed` (with the reason) when it
  // refused — restored into an empty box, or retained separately beside a newer draft
  const [sendState, setSendState] = useState<
    { state: 'sending' | 'sent'; key: string } | { state: 'failed'; key: string; error: string; retained?: boolean } | null>(null)
  const sendSeq = useRef(0)
  const [attached, setAttached] = useState<{ name: string; path: string; bytes: number }[]>(
    () => initialDraft?.attached ?? [])
  useEffect(() => {
    if (draftKey) writeComposerDraft(draftKey, { text: draft, attached, object: objectReply, selections, notice: noticeArmed })
  }, [draftKey, draft, attached, objectReply, selections, noticeArmed])
  const caretToEnd = useRef(false)
  useLayoutEffect(() => {
    if (!caretToEnd.current) return
    caretToEnd.current = false
    const ta = taRef.current
    if (!ta) return
    ta.focus({ preventScroll: true })
    const len = ta.value.length
    try { ta.setSelectionRange(len, len) } catch { /* non-selectable */ }
  }, [draft])
  // (always called, as hooks are; with no `history` it has nothing to walk and writes nothing)
  const [sentHistory, setSentHistory] = useState<HistoryEntry[]>(() => history ? readHistory(history.slug, history.id) : [])
  const hist = useHistoryNav({ slug: history?.slug ?? '', id: history?.id ?? '', history: sentHistory, text: draft,
    setText: (value) => { currentDraft.current.draft = value; setDraft(value) }, field: () => taRef.current })
  // ⚠ ESCAPE IS THE WALK'S WHILE A RECALLED MESSAGE IS IN THE BOX. A modal's
  // frame hears Escape on the window before the text box does (useEsc), and
  // would close the panel under a walk that only meant to return to its draft.
  // On top of the Escape stack, this entry takes the key instead.
  const restoreDraft = hist.restore
  useEsc(useCallback(() => { restoreDraft() }, [restoreDraft]), !!history && hist.at !== null)
  // on top of the Escape stack while a file is in the box, for the same reason as the walk above
  useEsc(useCallback(() => { setAttached(files => files.slice(0, -1)) }, []), escapeRemovesFile && attached.length > 0)
  // the desk's box follows its text's height (composerautosize.ts), also when
  // a draft is restored or a send empties it
  const deskLayout = !!desk
  useLayoutEffect(() => { if (deskLayout) resizeComposer(taRef.current) }, [deskLayout, draft])
  const [broadcastArmed, setBroadcastArmed] = useState(false)
  const onBroadcastArmed = broadcast?.onArmed
  useEffect(() => { onBroadcastArmed?.(broadcastArmed) }, [onBroadcastArmed, broadcastArmed])
  const fileRef = useRef<HTMLInputElement | null>(null)
  // sketches attached here and not sent yet, by path: what they were made from, so the pencil reopens them
  const made = useRef(new Map<string, Made>())
  const madeFor = useRef(new WeakMap<File, Made>())
  const attachable = Boolean(slug && target) && !sendDisabled
  const staging = useStaging((file, options) => slug && target ? uploadFile(slug, target, file, options.signal) : Promise.reject(Error('Choose a recipient first')),
    (file, r) => {
      const attachment = { name: file.name, path: r.path, bytes: r.bytes }
      currentDraft.current.attached = [...currentDraft.current.attached, attachment]
      setAttached(a => [...a, attachment])
      const mk = madeFor.current.get(file)
      if (mk) made.current.set(r.path, mk)
    })
  const attach = staging.add
  // ---- sketches (docs/sketches.md; only with `sketch`)
  const [sheet, setSheet] = useState<{ req: SketchRequest; doc: Document } | null>(null)
  const clipMenu = useContextMenu(toast)
  const foldOut = (e: React.MouseEvent<HTMLButtonElement>) => clipMenu.open(e, [
    // "Attach files" is the paperclip's own picker (the button's file input)
    { label: 'Attach files', onSelect: () => { const picker = fileRef.current; picker?.click() } },
    { label: 'New Sketch', onSelect: () => openSheet({ mode: 'blank' }) },
  ], e.currentTarget)
  const openSheet = (req: SketchRequest) => setSheet(old => {
    revokeSketch(old?.req)
    return { req, doc: taRef.current?.ownerDocument ?? document }
  })
  const closeSheet = useCallback(() => setSheet(old => { revokeSketch(old?.req); return null }), [])
  /** The sheet's png goes up like any attached file; a reopened one replaces its file. What is written stays as it is:
   *  pin notes travel in the png (user 2026-12-07 ma72307ab8a62). */
  const takeSketch = (png: File, m: Made) => {
    if (!attachable) throw new Error('this message box cannot attach files now')
    const replaced = m.replaces && currentDraft.current.attached.some(a => a.path === m.replaces!.source) ? m.replaces : null
    if (replaced) {
      currentDraft.current.attached = currentDraft.current.attached.filter(a => a.path !== replaced.source)
      setAttached(x => x.filter(a => a.path !== replaced.source))
      made.current.delete(replaced.source)
    }
    madeFor.current.set(png, m)
    attach(png)
    taRef.current?.focus({ preventScroll: true })
  }
  /** The pencil on a picture attached here: a sketch made here opens again (Edit sketch); any other picture opens
   *  Sketch on it, and saving replaces it (Cancel keeps it). */
  const reopenSketch = (a: { name: string; path: string }) => {
    const mk = made.current.get(a.path)
    if (mk) {
      openSheet({ mode: 'edit', doc: mk.doc, attached: { source: a.path },
        ...(mk.picture ? { picture: { url: URL.createObjectURL(mk.picture.blob), name: mk.picture.name, bg: mk.picture.bg } } : {}) })
      return
    }
    void fetch(fileUrl(slug!, target!, a.path)).then(r => (r.ok ? r.blob() : Promise.reject(new Error(`HTTP ${r.status}`))))
      .then(b => openSheet({ mode: 'over', url: URL.createObjectURL(b), name: a.name, attached: { source: a.path } }),
        (e: Error) => toast?.([`couldn't open ${a.name}: ${e.message}`]))
  }
  // a picture in the host's conversation: its sketch to edit, or the picture to sketch on (never both offered)
  const opening = useRef(false)
  const openFromChat: SketchOpener = (url, name, onTaken) => {
    if (opening.current || !attachable) return
    opening.current = true
    void readSketchHead(url, name).then(async doc => {
      if (doc && !doc.over) { openSheet({ mode: 'edit', doc, onTaken }); return }
      const r = await fetch(url)
      if (!r.ok) throw new Error(`HTTP ${r.status}`)
      const blob = await r.blob()
      // a sketch over a picture: the whole png, its shapes checked again and the picture it carries under the page
      if (doc) {
        const bytes = new Uint8Array(await blob.arrayBuffer())
        const d = parseDoc(readTextChunk(bytes, SKETCH_KEY)), pic = d && carriedPicture(d, bytes)
        // a carried picture that doesn't decode (or is too large) opens flat: Sketch on it over the png itself (B1)
        if (d && pic && d.bg && await usablePicture(pic, async b => { const i = await createImageBitmap(b); const s = { width: i.width, height: i.height }; i.close(); return s })) {
          const type = pic[0] === 0xff && pic[1] === 0xd8 ? 'image/jpeg' : 'image/png'
          openSheet({ mode: 'edit', doc: d, picture: { url: URL.createObjectURL(new Blob([pic.slice() as BlobPart], { type })), name, bg: d.bg }, onTaken })
          return
        }
      }
      openSheet({ mode: 'over', url: URL.createObjectURL(blob), name, onTaken })
    }).catch((e: Error) => toast?.([`couldn't open ${name}: ${e.message}`])).finally(() => { opening.current = false })
  }
  const opener = useRef(openFromChat); opener.current = openFromChat
  useEffect(() => {
    if (!sketch) return
    const open: SketchOpener = (url, name, onTaken) => opener.current(url, name, onTaken)
    sketch.current = open
    return () => { if (sketch.current === open) sketch.current = null }
  }, [sketch])
  useEffect(() => () => closeSheet(), [closeSheet])
  if (attachRef) attachRef.current = attachable ? attach : null
  if (stageObjectRef) stageObjectRef.current = (value) => {
    currentDraft.current.object = value
    setObjectReply(value)
    taRef.current?.focus({ preventScroll: true })
  }
  useEffect(() => () => { if (stageObjectRef) stageObjectRef.current = null }, [stageObjectRef])
  if (emptyRef) emptyRef.current = () => (
    !sendDisabled
    && currentDraft.current.draft === ''
    && currentDraft.current.attached.length === 0
    && staging.rows.length === 0
    && !currentDraft.current.object
    && selectionRef.current.length === 0
  )
  if (restoreRef) restoreRef.current = ({ text, attached: files, overwrite, object, selections: restoredSelections, notice }) => {
    if (overwrite) {
      const nextObject = object ?? null
      const nextSelections = restoredSelections ?? []
      const nextNotice = Boolean(notice)
      currentDraft.current = { ...currentDraft.current, draft: text, attached: files, object: nextObject }
      selectionRef.current = nextSelections
      staging.newDraft()
      if (history) hist.reset()
      setSendState(null)
      setDraft(text); setAttached(files); setObjectReply(nextObject); setSelections(nextSelections); setNoticeArmed(nextNotice)
      if (draftKey) writeComposerDraft(draftKey, { text, attached: files, object: nextObject, selections: nextSelections, notice: nextNotice })
      caretToEnd.current = true
      taRef.current?.focus({ preventScroll: true })
      return
    }
    const draftNow = currentDraft.current.draft
    const merged = draftNow.trim() ? text + '\n\n' + draftNow : text
    const allFiles = [...files, ...currentDraft.current.attached.filter(a => !files.some(f => f.path === a.path))]
    currentDraft.current = { ...currentDraft.current, draft: merged, attached: allFiles }
    setDraft(merged); setAttached(allFiles)
    taRef.current?.focus({ preventScroll: true })
  }
  // Capture edits synchronously too: an HTTP refusal can resolve before React
  // paints a newly staged object or completed upload.
  const currentDraft = useRef({ draft, attached, object: objectReply, blocked: staging.blocked })
  currentDraft.current = { draft, attached, object: objectReply, blocked: staging.blocked }
  const occupied = () => Boolean(currentDraft.current.draft.length || currentDraft.current.attached.length
    || currentDraft.current.object || selectionRef.current.length || currentDraft.current.blocked())
  const restoreSelectionReply = (saved: FailedSelectionReply) => {
    // Never replace a newer draft, including a selection/object/upload without text.
    if (currentComposerKey.current !== saved.key || occupied()) return
    selectionRef.current = saved.selections
    setSelections(saved.selections); setDraft(saved.draft); setAttached(saved.attached); setObjectReply(saved.object)
    setFailedSelectionDrafts(current => current.filter(entry => entry.id !== saved.id))
    setSendState(null)
    taRef.current?.focus({ preventScroll: true })
  }
  const send = () => {
    const t = draft.trim()
    if ((!t && !attached.length) || sendDisabled || staging.blocked()) return
    const paths = attached.map((a) => a.path)
    // DISARMS ON SEND ONLY — not on Escape, not on clearing the text, not on
    // switching recipient. Same rule as the desk composer (b38d9d9 §3), and
    // disarmed at submission rather than on success, so a refused send does
    // not leave a live notice armed behind a toast the user already read.
    const armed = noticeArmed
    if (noticeArmed) setNoticeArmed(false)
    // THE BOX EMPTIES ON THE CLICK (docket v3-sending-a-reply-to-a-mail-
    // takes-about-half-a, 2026-09-30): it used to stay locked on the typed
    // text until the server answered, and the inbox's answer includes marking
    // the replied-to mail read, so a reply took about half a second to
    // register. Same principle as an answered card (point 31). A refused send
    // puts the text and attachments back. Selected replies stay separate when
    // a newer draft exists; ordinary replies retain the historical text merge.
    const sentDraft = draft
    const sentAttached = attached
    const sentObjectReply = objectReply
    const sentSelections = selections
    const sentKey=composerKey
    // sending appends to the history and returns the box to its newest end, as the desk's does
    if (history) { if (recordSent(history.slug, history.id, t)) setSentHistory(readHistory(history.slug, history.id)); hist.reset() }
    currentDraft.current = { draft: '', attached: [], object: null, blocked: staging.blocked }
    selectionRef.current = []
    setSelections([])
    setObjectReply(null)
    setDraft(''); setAttached([]); staging.newDraft()
    const sendingBroadcast = broadcastArmed
    const res = Promise.resolve().then(() => onSend(t, paths.length ? paths : undefined, armed, sendingBroadcast,
      sentObjectReply ? composerTarget(sentObjectReply) : undefined, sentSelections.map(({target,selection}) => ({target,selection})), sentAttached,
      { object: sentObjectReply, selections: sentSelections }))
    if (res && typeof (res as Promise<unknown>).then === 'function') {
      const mine = ++sendSeq.current
      setSendState({ state: 'sending', key: sentKey })
      Promise.resolve(res)
        .then(() => {
          if (sendSeq.current === mine) {
            setSendState({ state: 'sent', key: sentKey })
            if (sendingBroadcast) setBroadcastArmed(false)
          }
        })
        .catch((e: unknown) => {
          const error = e instanceof Error ? e.message : String(e)
          if (sentSelections.length) {
            const sameComposer = currentComposerKey.current === sentKey
            const retained = !sameComposer || occupied()
            if (retained) {
              // Each refused submission keeps its own bounded selection list. Combining
              // it with a newer draft would either discard content or exceed that bound.
              setFailedSelectionDrafts(current => [...current, { id: mine, key: sentKey, target, error,
                draft: sentDraft, selections: sentSelections, attached: sentAttached, object: sentObjectReply }])
              if (!sameComposer) toast?.([`Reply not sent; saved for ${target}. Return to that reply box and use Restore reply.`])
            } else {
              currentDraft.current = { draft: sentDraft, attached: sentAttached, object: sentObjectReply, blocked: staging.blocked }
              selectionRef.current = sentSelections
              setSelections(sentSelections); setObjectReply(sentObjectReply); setDraft(sentDraft); setAttached(sentAttached)
            }
            if (sendSeq.current === mine) setSendState({ state: 'failed', key: sentKey, error, retained })
            return
          }
          currentDraft.current = {
            draft: currentDraft.current.draft.trim() ? sentDraft + '\n\n' + currentDraft.current.draft : sentDraft,
            attached: [...sentAttached, ...currentDraft.current.attached],
            object: currentDraft.current.object ?? sentObjectReply, blocked: staging.blocked,
          }
          setObjectReply(current => current ?? sentObjectReply)
          setDraft((cur) => (cur.trim() ? sentDraft + '\n\n' + cur : sentDraft))
          setAttached((cur) => [...sentAttached, ...cur])
          if (sendSeq.current === mine) {
            setSendState({ state: 'failed', key: sentKey, error })
          }
        })
    }
  }
  // the megaphone: in the left column of a plain reply box (a presentation reader's), but in a
  // desk-shaped box (a project's chat) on the RIGHT, its own row over send, where the project
  // desk's composer has it (USER 2026-11-25 13:02:57Z mccd2710e1a87)
  const megaphone = broadcast && <button className={'cc-broadcast-toggle' + (broadcastArmed ? ' armed' : '')}
        type="button" disabled={sendDisabled || broadcast.members === 0} aria-pressed={broadcastArmed}
        aria-label={broadcast.inbox ? megaphoneWords(broadcast.project, broadcast.members, broadcastArmed).label
          : broadcastArmed ? `Megaphone on: reply goes to all ${broadcast.members} agents under ${broadcast.project}`
          : `Megaphone: send this reply to all ${broadcast.members} agents under ${broadcast.project}`}
        title={broadcast.inbox ? megaphoneWords(broadcast.project, broadcast.members, broadcastArmed).title
          : broadcast.members === 0 ? `no agent works under ${broadcast.project} yet`
          : broadcastArmed ? `on: this reply goes to all ${broadcast.members} agents under ${broadcast.project}; click or press Alt+B to turn it off`
            : `send this reply to all ${broadcast.members} agents under ${broadcast.project} (Alt+B)`}
        onClick={() => setBroadcastArmed((v) => !v)}>
        <CampaignIcon fontSize="inherit" />
      </button>
  return (
    <>
      <SelectionDrafts selections={selections} onRemove={index=>setSelections(current=>current.filter((_,i)=>i!==index))} onClear={()=>setSelections([])} />
      {objectReply && <ObjectReplyDraft target={objectReply} onRemove={() => setObjectReply(null)} />}
      {attached.length > 0 && (
        <div className="attach-row">
          {attached.map((a, i) => (isImg(a.name)
            ? <AttachThumb key={a.path + i} href={fileUrl(slug!, target!, a.path)}
                name={a.name} meta={fmtBytes(a.bytes)}
                onRemove={() => setAttached((x) => x.filter((_, j) => j !== i))}
                {...(sketch && attachable ? { onEdit: () => reopenSketch(a), editLabel: made.current.has(a.path) ? 'Edit sketch' : 'Sketch on it' } : {})} />
            : <span key={a.path + i} className="attach-chip">
                <FileIcon fontSize="inherit" /> {a.name}
                <span className="dim"> {fmtBytes(a.bytes)}</span>
                <button className="chip-x" title="remove from this reply"
                  onClick={() => setAttached((x) => x.filter((_, j) => j !== i))}>
                  <CloseIcon fontSize="inherit" /></button>
              </span>
          ))}
        </div>
      )}
      <StagingRows staging={staging} />
      {sheet && <SketchSheet key={sheet.req.mode + (sheet.req.mode === 'blank' ? '' : sheet.req.mode === 'over' ? sheet.req.url : sheet.req.attached?.source ?? '')}
        req={sheet.req} doc={sheet.doc} onClose={closeSheet} take={takeSketch} />}
      {/* the desk composer's own two notes while a recalled message is in the box */}
      {history && hist.entry && !hist.entry.delivered && <div className="dim composer-history-note" role="status">
        recalled from history - this message was never sent
      </div>}
      {history && hist.stashed && <div className="dim composer-history-note" role="status">
        press down / esc to return to your draft
      </div>}
      <div className={(desk ? 'cc-composer' + (desk.armed ? ' ' + desk.armed : '') : 'mail-reply')
          + (noticeArmed ? ' notice-armed' : '') + (broadcastArmed ? ' broadcast-armed' : '')}
        onClick={focusComposerBackground}
        data-panel-draft={draft.length > 0 || attached.length > 0 || selections.length > 0 || staging.rows.length > 0
          || sendState?.state === 'sending' || failedSelectionDrafts.length > 0 || undefined}>
        {/* the composer's left column, exactly as the desk composer builds it
            (b38d9d9): the notice toggle ABOVE the attach button, both in the
            same `.cc-btnstack`, the stack's bottom on the composer baseline.
            Reuses .cc-attach / .cc-notice-toggle / .cc-btnstack rather than
            inventing new classes — same 24px circle family, no scoping hazard
            the way `aside`/`.event-row-kind` had, since none of them was ever
            a bare-tag rule to begin with. */}
        <div className="cc-btnstack">
          {/* NO DISABLED STATE FOR AN UNSUPPORTED RECIPIENT, on purpose
               (b38d9d9 §4): the server decides whether a notice is possible
               and silently sends ordinary mail when it is not, so greying the
               button would be this renderer guessing at a rule it does not
               own. It follows `sendDisabled` only, like the draft. */}
          <button className={'cc-notice-toggle' + (noticeArmed ? ' armed' : '')}
              type="button"
              disabled={sendDisabled}
              aria-label={noticeArmed ? 'Notice-send armed: this reply arrives as a passive notice' : 'Notice-send: send this reply as a passive notice'}
              title={noticeArmed ? 'Notice-send armed: this reply will arrive as a passive notice without waking the recipient (Alt+N)' : 'Send this reply as a passive notice without waking the recipient (Alt+N)'}
              onClick={() => setNoticeArmed((v) => !v)}>
              {noticeArmed ? <NotificationsOffIcon fontSize="inherit" /> : <NotificationsIcon fontSize="inherit" />}
          </button>
          {!desk && megaphone}
          <button type="button" className="cc-attach" disabled={!attachable}
            title={slug && target ? (sketch ? 'attach files or sketch' : 'attach a file') : 'attachments need a recipient first'}
            aria-haspopup={sketch ? 'menu' : undefined}
            // the chats' paperclip folds out: attach files, or sketch (as Hubchat's, docs/sketches.md)
            onClick={(e) => { if (sketch) { foldOut(e) } else { fileRef.current?.click() } }}>
            <AttachIcon fontSize="inherit" /></button>
          {clipMenu.node}
        </div>
        <input type="file" ref={fileRef} style={{ display: 'none' }} multiple
          onChange={(e) => {
            [...(e.target.files ?? [])].forEach(attach)
            e.target.value = ''
          }} />
        <textarea data-stall-id="mail-reply" ref={taRef} rows={2} value={draft}
          title={enterKey.hint}
          placeholder={placeholder ?? (broadcastArmed && broadcast && !broadcast.inbox
            ? `reply to all ${broadcast.members} agent${broadcast.members === 1 ? '' : 's'} under ${broadcast.project}…`
            : target ? `reply to ${target}…` : 'reply…')}
          onChange={(e) => { currentDraft.current.draft = e.target.value; setDraft(e.target.value); mentions.syncCaret() }}
          onSelect={mentions.syncCaret}
          onClick={mentions.syncCaret}
          onKeyUp={mentions.syncCaret}
          onPaste={(e) => {
            if (attachable && e.clipboardData?.files?.length) {
              e.preventDefault()
              ;[...e.clipboardData.files].forEach(attach)
            }
          }}
          onKeyDown={(e) => {
            if (mentions.onKeyDown(e)) return
            // Ctrl+Z (Cmd+Z on macOS) in an empty box unsends the latest own message
            // (showing the exact refusal toast if already read/delivered); leaves non-empty
            // text undo and ArrowUp history recall untouched.
            const undoMod = isMacPlatform() ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey
            if (onUnsendLast && !e.defaultPrevented && undoMod && !e.shiftKey && !e.altKey && !e.repeat
              && !e.nativeEvent.isComposing && !sendDisabled
              && e.key.toLowerCase() === 'z'
              && currentDraft.current.draft === ''
              && currentDraft.current.attached.length === 0
              && staging.rows.length === 0
              && !currentDraft.current.object
              && selectionRef.current.length === 0) {
              if (hasOpenMenuOrDialog(e.currentTarget.ownerDocument, e.currentTarget.closest('.dm-panel'))) {
                return
              }
              if (onUnsendLast()) {
                e.preventDefault()
                e.stopPropagation()
              }
              return
            }
            if (e.key === 'Escape' && selections.length) { e.preventDefault(); e.stopPropagation(); setSelections([]); return }
            if (e.key === 'Escape' && objectReply) { e.preventDefault(); e.stopPropagation(); setObjectReply(null); return }
            // Alt+N, the desk composer's own shortcut. Checked BEFORE Enter so
            // the two can never race, and it returns rather than falling
            // through — Alt+N is not a send.
            if (e.altKey && (e.key === 'n' || e.key === 'N')) {
              e.preventDefault()
              if (!sendDisabled) setNoticeArmed((v) => !v)
              return
            }
            if (broadcast && e.altKey && (e.key === 'b' || e.key === 'B')) {
              e.preventDefault()
              e.stopPropagation()
              if (!sendDisabled && broadcast.members > 0) setBroadcastArmed((v) => !v)
              return
            }
            if (history && hist.onKeyDown(e)) return
            if (enterKey.sends(e) && (draft.trim() || attached.length) && !sendDisabled) {
              e.preventDefault()
              send()
            }
          }} />
        {mentions.menu}
        {/* a stable class, not `.mail-reply button:last-of-type` — this used
            to be the ONLY button `.mail-reply` had, and several tests query
            it that way; the new attach button ahead of it made that
            positional match silently pick the wrong element instead of
            failing loudly, which is worse */}
        {desk
          ? <div className="cc-controls" onClick={(e) => e.stopPropagation()}>
              <div className="cc-fast-row">{desk.fast}</div>
              {megaphone && <div className="cc-cast-row">{megaphone}</div>}
              <div className="cc-primary-row">
                {desk.primary}
                {/* the desk's round send, with its glyph; the word is its name */}
                <button className="cc-send mail-reply-send" aria-label={sendLabel}
                  title={`${sendTitle ?? sendLabel} (${enterKey.hint})`}
                  disabled={(!draft.trim() && !attached.length) || sendDisabled || staging.rows.length>0} onClick={send}>
                  <ArrowUpIcon fontSize="inherit" />
                </button>
              </div>
            </div>
          : <button className="mail-reply-send"
              title={sendTitle ? `${sendTitle} (${enterKey.hint})` : enterKey.hint}
              disabled={(!draft.trim() && !attached.length) || sendDisabled || staging.rows.length>0} onClick={send}>
              {sendLabel}
            </button>}
      </div>
      {sendState && sendState.key === composerKey && !quietSent && (
        <div className={'mail-reply-state dim' + (sendState.state === 'failed' ? ' failed' : '')}
          role={sendState.state === 'failed' ? 'alert' : 'status'}>
          {sendState.state === 'failed'
            ? `not sent: ${sendState.error} — ${sendState.retained ? 'your newer draft is unchanged; the refused reply is saved separately below' : 'your text is back in the box'}`
            : `${sendState.state === 'sending' ? 'sending' : 'sent'}${target ? ` to ${target}` : ''}`
              + (sendState.state === 'sending' ? '…' : '')}
        </div>
      )}
      {failedSelectionDrafts.filter(saved => saved.key === composerKey).map(saved => (
        <details className="mail-reply-recovery" key={saved.id}>
          <summary>Reply not sent{saved.target ? ` to ${saved.target}` : ''} — {saved.selections.length} selected {saved.selections.length === 1 ? 'passage' : 'passages'}</summary>
          <p role="alert">{saved.error}</p>
          <div style={{ whiteSpace: 'pre-wrap' }}>{saved.draft}</div>
          {saved.attached.length > 0 && <ul>{saved.attached.map((file, index) => <li key={index}>{file.name} · {fmtBytes(file.bytes)}</li>)}</ul>}
          {saved.object && <ObjectReplyDraft target={saved.object} />}
          <PassageQuotes all quotes={saved.selections} />
          <p className="dim">{occupied() ? 'Send or clear the current draft before restoring this reply.' : 'Restoring fills this box without sending.'}</p>
          <button type="button" className="mail-reply-restore" disabled={occupied()}
            onClick={() => restoreSelectionReply(saved)}>Restore reply</button>
        </details>
      ))}
      {below && <div className="mail-reply-below">{below}</div>}
    </>
  )
}
/** Audience chip rows fold their RETIRED entries behind one toggle chip
 *  (user feature 2026-08-17, "all audience holding types") — the same
 *  collapse as the desk footer's retired reports (F-01). `ids` are the
 *  retired entries only; the host draws its own chip shape via `render`,
 *  so the fold works for user-audience holders, org-mailbox holders, and a
 *  desk's held-audience badges alike. */
export function RetiredFold({ ids, render }: {
  ids: string[]
  render: (id: string) => ReactNode
}) {
  const [open, setOpen] = useState(false)
  const hideRetired = useHideRetired()
  if (hideRetired || !ids.length) return null
  return (<>
    <button type="button" className="badge dim retired-fold"
      title={open ? 'collapse the retired entries' : ids.join(', ')}
      onClick={() => setOpen((o) => !o)}>
      {open ? 'hide retired' : `${ids.length} retired`}
    </button>
    {open && ids.map(render)}
  </>)
}

// Audience holders are a reader-facing list in both mail surfaces. Seven fit
// on one row in the standard mail panel; the eighth begins a second, so eight
// is the first point where the list costs a whole extra line. Unlike retired
// entries (which have their own lifecycle fold above), this fold is for LIVE
// holders and starts shut: a busy org should open its mail to the useful
// summary, not a wall of revoke chips. It deliberately shares RetiredFold's
// local, per-open-panel disclosure behaviour rather than storing a preference:
// expanding is an inspection, not a browser-wide change of how audiences work.
export const AUDIENCE_FOLD_LIMIT = 8

export function AudienceFold({ ids, label, alert = false, render, limit = AUDIENCE_FOLD_LIMIT }: {
  ids: string[]
  /** plural visible noun, e.g. "audience holders" */
  label: string
  /** org mailboxes expect one holder: a larger folded count is an anomaly */
  alert?: boolean
  render: (id: string) => ReactNode
  /** folds from this many ids up; the desk's jump cards pass their own */
  limit?: number
}) {
  const [open, setOpen] = useState(false)
  if (!ids.length) return null
  if (ids.length < limit) return <>{ids.map(render)}</>
  const summary = `${ids.length} ${label}`
  return (<>
    <button type="button"
      className={'badge dim audience-fold' + (alert ? ' alert' : '')}
      data-audience-fold aria-expanded={open}
      title={open ? `collapse ${summary}` : `show ${summary}: ${ids.join(', ')}`}
      onClick={() => setOpen((o) => !o)}>
      {alert && '⚠ '}{open ? `hide ${summary}` : summary}
    </button>
    {open && ids.map(render)}
  </>)
}

/** One labeled holder row shared by the user's inbox and the org mailbox.
 * Each surface supplies its own revoke action; presentation and identity stay
 * identical while audience authority remains owned by the caller. */
export function AudienceHolderRows({ ids, nodes, onRemove, audienceTarget = USER,
  audienceTargetKind, label = 'audience holders', foldLabel = label, alert = false, onFocusAgent, acting,
}: {
  ids: string[]
  nodes: ReadonlyMap<string, CanvasNode>
  onRemove: (id: string) => void
  audienceTarget?: string
  audienceTargetKind?: string
  label?: string
  foldLabel?: string
  alert?: boolean
  onFocusAgent?: (agentId: string) => void
  /** the weak link acting as the holder (failover): its badge says so */
  acting?: string | null
}) {
  if (!ids.length) return null
  const live = ids.filter((id) => nodes.get(id)?.state === 'live')
  const retired = ids.filter((id) => nodes.get(id)?.state !== 'live')
  const render = (id: string, dim = false) => (
    <span key={id} className={'badge aud-badge ' + (dim ? 'dim' : 'free') + (id === acting ? ' acting' : '')}
      title={(id === acting ? ACTING_HOLDER_TIP + '\n' : '') + audienceGrantTooltip(audienceTarget, audienceTarget === EXTERN ? nodes.get(id)?.kind : audienceTargetKind)}>
      <HearingIcon fontSize="inherit" />
      <AgentName id={id} tier={nodes.get(id)?.tier}
        onFocus={onFocusAgent ? (agentId: string) => onFocusAgent(agentId) : undefined} />
      {id === acting && <span className="acting-tag">acting holder</span>}
      <button className="chip-x" title="Revoke" type="button"
        onClick={() => onRemove(id)}><CloseIcon fontSize="inherit" /></button>
    </span>
  )
  return <>
    <div className="field-label">{label}</div>
    <div className="row aud-holders-row" style={{ alignItems: 'center', flexWrap: 'wrap' }}>
      <AudienceFold ids={live} label={foldLabel} alert={alert && live.length > 1}
        render={(id) => render(id)} />
      <RetiredFold ids={retired} render={(id) => render(id, true)} />
    </div>
  </>
}

// The node's own mailbox (user ruling: its own tab, separate from history),
// with the same folders as the user's: inbox + sent.
interface InboxViewProps {
  slug: string
  nid: string
  /** Same authoritative total as canvas badges; mailbox rows are windowed. */
  unreadCount?: number
  /** must RETURN the retract promise (and rethrow on failure) — the optimistic
   *  hide below rolls back on rejection, and a swallowed error would leave the
   *  mail on the server but invisible here until remount */
  onRetract?: (m: MailRow) => Promise<unknown> | void
  jumpTo?: string | null
  /** the REQUEST's identity: a repeat click on the same target is a new
   *  request, an unrelated repoll is not (`jumpKey`) */
  jumpSeq?: number | null
  /** the inbox owner's tier: its unread count wears that agent's provider */
  tier?: string | null
  onFocusAgent?: (agentId: string) => void
  /** the SENDERS' models, for the chip beside each name. Resolved by the
   *  caller because only it holds the tree; omitted, no chip is drawn. */
  tierOf?: (id: string) => string | null | undefined
  /** does the tree hold a node by this id? Same contract as MailList's. */
  hasAgent?: (id: string) => boolean
  /** canonical references in the READING PANE's mail bodies. Forwarded
   *  verbatim to `MailList`, which owns the rendering — this panel adds no
   *  judgement of its own, because a second opinion about the same token is
   *  exactly what one shared world exists to prevent. */
  refs?: { world: RefWorld; onOpen?: (r: ResolvedRef) => void }
  /** the surface's toast, for the row menu's copy confirmations */
  toast?: ToastFn
  /** forwarded to MailList: collapse the list into an overlay panel when the
   *  surface around it is narrow. The MODAL form sets it; the same view on the
   *  agent desk does not (see MailListProps.collapsible). */
  collapsible?: boolean
  /** a project's mailbox: forwarded to both folders (MailListProps.projectMail) */
  projectMail?: boolean
  /** folders after inbox and sent that the HOST draws (the project desk's
   *  mail listeners, user 2026-10-19 19:05Z) */
  extraFolders?: InboxExtraFolder[]
  /** the host asking for a folder (the project's mail card opening its
   *  listeners): a new `seq` is a new request; the same one again is not */
  folderAsk?: { folder: string; seq: number } | null
  /** a folder the reader picked in the folder strip, for a host that
   *  remembers it (the project desk's Mail tab, user 2026-10-20 06:22Z); a
   *  folder a jump or a host request opened is not a pick */
  onFolderPick?: (folder: string) => void
  /** controls the host puts at the end of the folder strip on every folder:
   *  the project desk's Join mail queue, left of the tab's pin / pop-out /
   *  modal buttons (docket slots-tab-header-hold-n-slots-button-with-number) */
  folderTools?: ReactNode
}

/** A folder the host draws in the mail pane: `id` is its name on the folder
 *  strip, `count` its badge, `render` gets the mailbox rows loaded here
 *  (waiting and delivered). */
export interface InboxExtraFolder {
  id: string
  count?: number
  /** `rows`: the waiting mail first (marked `_wait`, oldest first, as the engine hands it out), then the delivered;
   *  `waiting`: the inbox tab's own count of waiting mail, which may pass the loaded window */
  render: (rows: MailRow[], waiting: number) => ReactNode
}

// Only a plain delivery uses the compact marker. Ack/release/dead-letter
// states retain their distinct labels; the recorded claim time is not sent-at.
const plainDelivery = (q: MailQueueState) =>
  Boolean(q.held_by && !q.ack && !q.acked_at && !q.ack_of && !q.dead_letter && !q.purged && !q.released)
interface QueueLabel {
  text: string
  title: string
  /** the agent the label names, split out of its words: [before, id, after] */
  named?: [string, string, string]
}
/** every other queue state's label and tooltip; an empty label shows nothing */
function queueLabel(q: MailQueueState): QueueLabel {
  const naming = (before: string, id: string | undefined, after: string, title: string): QueueLabel =>
    ({ text: before + (id ?? '?') + after, title, named: id ? [before, id, after] : undefined })
  return q.follow_up_to ? { text: `follow-up to ${q.follow_up_to}`, title: `the sender's follow-up to their earlier message, queued with job ${q.follow_up_to}` }
    : q.ack_of ? { text: `ack of ${q.ack_of}`, title: `the completion record that acks mail ${q.ack_of}` }
    : q.dead_letter ? { text: 'dead letter', title: `handed out ${q.dead_letter.attempts ?? '?'} times without an ack; the last holder, `
      + `${q.dead_letter.by ?? '?'}, ${q.dead_letter.why ?? 'let it go'}. It will not be handed out again.` }
    : q.purged ? { text: 'purged', title: `purged from the queue by ${q.purged.by ?? '?'} before anyone took it` }
    : q.released ? naming('released (', q.released.by, ')', `back in the queue: ${q.released.by ?? 'its holder'} ${q.released.why ?? 'let it go'}`)
      : q.acked_at ? naming('acked by ', q.held_by, '', `${q.held_by} acked it${q.ack_mail ? ` with ${q.ack_mail}` : ''}`)
        : q.ack ? naming('', q.held_by, ' · awaiting ack', `handed to ${q.held_by}, who gets no more project mail until it acks this one`)
          : q.held_by ? { text: `delivered to ${q.held_by}`, title: `the project's queue delivered it to ${q.held_by}`
            + (q.ack_waived_at ? ' (its ack was waived when the queue left ack mode)' : '') } : { text: '', title: '' }
}
/** does this queue state draw a QueueChip? A row that shows one gives it a
 *  line of its own (MailRowView). */
export const showsQueueState = (q: MailQueueState | undefined) =>
  Boolean(q && (plainDelivery(q) || queueLabel(q).text))

/** A project mail's queue state, on its row's meta line and in the reading
 *  pane's header (user 2026-10-18 08:01Z): handed to an agent, waiting for
 *  its ack, acked, released back to the queue, or an ack record. Every agent
 *  it names is the shared `AgentName` wearing that agent's model card, as the
 *  sender beside it does (user 2026-10-18 17:01Z: "recipients are still
 *  missing model icon cards in project mailboxes"). `queue-agent`: an outline
 *  chip whose words name that agent. */
export function QueueChip({ q, onFocusAgent, hasAgent, tierOf }: {
  q: MailQueueState
  onFocusAgent?: (id: string) => void
  hasAgent?: (id: string) => boolean
  /** the named agent's model, for its card: MailListProps.tierOf's contract */
  tierOf?: (id: string) => string | null | undefined
}) {
  const focus = onFocusAgent
  // the user (the engine's "user") is the standard @user mention, not a name nobody has
  const agent = (id: string, why: string, prefix?: string) => isUserName(id) ? <UserMention />
    : <AgentName id={id} prefix={prefix} why={why}
      tier={tierOf?.(id)} onFocus={focus && hasAgent?.(id) ? (aid: string) => focus(aid) : undefined} />
  if (plainDelivery(q) && q.held_by) {
    const title = `delivered to ${q.held_by}`
      + (q.held_at ? ` at ${fmtFull(q.held_at)}` : ' — delivery time not recorded')
      + (q.ack_waived_at ? ' (its ack was waived when the queue left ack mode)' : '')
    return <span className="queuekind queue-delivery" title={title}>
      <span aria-hidden="true">→</span>
      {agent(q.held_by, title, '@')}
    </span>
  }
  const { text, title, named } = queueLabel(q)
  if (!text) return null
  const cls = 'queuekind' + (q.ack && !q.acked_at && !q.released ? ' awaiting' : '') + (q.dead_letter ? ' dead' : '')
  if (!named) return <span className={cls} title={title}>{text}</span>
  const [before, id, after] = named
  return <span className={cls + ' queue-agent'} title={title}>{before}{agent(id, title)}{after}</span>
}

export function InboxView({ slug, nid, unreadCount, onRetract, jumpTo, jumpSeq, tier, onFocusAgent, toast,
  tierOf, hasAgent, refs, collapsible, projectMail, extraFolders, folderAsk, onFolderPick, folderTools }: InboxViewProps) {
  const [chosen, setFolder] = useState(() => folderAsk?.folder ?? 'inbox')
  // a new request from the host opens its folder (a repoll is the same request)
  useEffect(() => { if (folderAsk) setFolder(folderAsk.folder) }, [folderAsk?.folder, folderAsk?.seq])
  const extra = extraFolders?.find((f) => f.id === chosen)
  // a host folder that is no longer offered falls back to the inbox
  const folder = extra || chosen === 'sent' ? chosen : 'inbox'
  // TRANSFERS IS ITS OWN TAB (USER 2026-11-25 m7202711b8122): offered while the
  // mailbox has any transfers (as its section was), or while it is open; the
  // mail lists keep their folder underneath, so coming back finds them as left
  const [transfers, setTransfers] = useState<TransferSummary>({ total: 0, active: 0 })
  const onTransfers = chosen === 'transfers'
  // G5: was a fetch keyed on the `pulse` prop, which meant it refreshed on turn
  // events and on nothing else — and a mail DELIVERY is not a turn event, so
  // the one panel whose whole job is showing mail was the one that did not
  // learn when mail arrived. Polled while mounted instead.
  const mailbox = useRecordMailbox(slug, nid)
  // ⚠ ALWAYS A MAIL FOLDER: the history hook adopts a folder only when it
  // reads that folder's pages, so a host folder handed to it never settled and
  // remade its box on every render (an endless update loop). A host folder
  // keeps the inbox's rows loaded, which is also what it is drawn from.
  const history = useMailboxHistory(slug, mailbox.value, folder === 'sent' ? 'sent' : 'inbox', true, 0, nid)
  const box = history.box
  // the exact question, for a reference that landed outside the window this
  // poll returns. Same box, same access — it is the one-row form of the
  // fetch above, not a wider one.
  const nodeLookup = useCallback(
    (id: string) => getMailById(slug, 'node', id, nid).then((r) => r.mail as MailRow | null),
    [slug, nid])
  // the ONE piece of local state left here: mails this user just retracted,
  // held only until the server's copy agrees. That is an uncommitted operation,
  // not a mirror of server data — the distinction the whole refactor turns on.
  const [dropped, setDropped] = useState<string[]>([])
  const pending = (box?.pending ?? []).filter((m) => !dropped.includes(m.id ?? ''))
  // ⚠ A LINK MUST OPEN THE FOLDER THE MESSAGE IS ACTUALLY IN. This box has
  // two, the panel opens on `inbox`, and the Sent list was not even given the
  // jump — so a reference to a message this agent SENT could never be found,
  // and the panel opened looking ordinary with the mail one unmarked click
  // away. The org mailbox has always done this; the node box had not.
  //
  // Keyed on the JUMP, not on the box: switching whenever the data changes
  // would drag the reader back out of a folder they had chosen by hand every
  // time the poll returned. `box` is in the deps because the answer is not
  // knowable until it has loaded, and the panel mounts before that.
  const foldedJump = useRef<string | null>(null)
  // the panel's own question about `jumpTo`, for the folder that has no
  // `lookup` and so is not the one asking. Not keyed on the request: every
  // path through the effect writes it, and the one path that does not run
  // (no `box`) renders "loading…" over any list that could read it.
  const [jumpAsk, setJumpAsk] = useState<'asking' | 'failed' | null>(null)
  // a deliberate retry, as in the list: nothing re-asks on its own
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
    const here = (rows: MailRow[] | undefined) =>
      (rows ?? []).some((m) => m.id === jumpTo)
    if (here(box.delivered) || here(box.pending)) { setFolder('inbox'); return }
    if (here(box.sent)) { setFolder('sent'); return }
    // ⚠ IN NEITHER LOADED LIST: THE PANEL ASKS, not the list. A list knows
    // only that the id is missing from ITS window, so the Sent list would ask
    // for a message the inbox list is holding and pull the reader out of the
    // folder they chose. The answer's folder is decided here:
    // `@mail:org/node/<nid>/<id>` names that node's RECEIVED mail.
    setJumpAsk('asking')
    Promise.resolve(nodeLookup(jumpTo))
      .then((m) => {
        if (askKey.current !== req) return
        setJumpAsk(null)
        // the node read answers for mail this box SENT as well as received (sender OR recipient): mail it sent to
        // someone else is in its Sent folder (View in @agent's outbox on an older row, bounce m782724ff17a3)
        if (m) setFolder(m.from === nid && m.to !== nid ? 'sent' : 'inbox')
      })
      .catch(() => {
        if (askKey.current !== req) return
        setJumpAsk('failed')
      })
    // ⚠ `jumpSeq` IS IN THE DEPS because this effect READS it. Without it a
    // repeat request never re-runs, and the latch compares a new key the
    // effect is never woken to look at.
  }, [jumpTo, jumpSeq, box, nodeLookup, askAgain])
  useEffect(() => {         // let go as soon as the server has caught up
    if (!box) return
    setDropped((d) => d.filter((id) => box.pending.some((m) => m.id === id)))
  }, [box])
  // the inbox tab's count; a host folder (the project's listeners) shows the same number
  const unread = unreadCount === undefined ? pending.length : Math.max(0, unreadCount
    - (box?.pending ?? []).filter(m => dropped.includes(m.id ?? '')).length)
  return (
    <div className="mailwrap" ref={mailbox.ref} onFocusCapture={mailbox.onFocus}>
      <MailFolders folder={onTransfers ? 'transfers' : folder}
        setFolder={(f) => { setFolder(f); if (f !== 'transfers') onFolderPick?.(f) }}
        unread={unread} tier={tier}
        folders={extraFolders?.length || transfers.total > 0 || onTransfers
          ? ['inbox', 'sent', ...(extraFolders ?? []).map((f) => f.id),
            ...(transfers.total > 0 || onTransfers ? ['transfers'] : [])] : undefined}
        counts={{ ...Object.fromEntries((extraFolders ?? []).map((f) => [f.id, f.count ?? 0])),
          transfers: transfers.active }}
        tools={folderTools} />
      <div className="mail-transfers-pane" hidden={!onTransfers}>
        <TransferPanel slug={slug} agent={nid} tab={{ visible: onTransfers }} onSummary={setTransfers} />
      </div>
      <div className="mailpane" hidden={onTransfers}>
        {extra ? extra.render([...pending.map((m) => ({ ...m, _wait: true })), ...(box?.delivered ?? [])], unread) : <>
        {history.error&&<div role="alert">Could not load older mail. <button onClick={history.retry}>Retry</button></div>}
        {mailbox.error ? <div className="dim pad" role="alert">Could not load mailbox. <button onClick={mailbox.retry}>Retry</button></div> : box == null
          ? <div className="dim pad">loading…</div>
          : folder === 'inbox'
            ? <MailList org={slug} boxOwner={nid} pending={pending} delivered={box.delivered}
                hasMore={history.hasMore} loadingMore={history.loading} onLoadMore={history.loadMore}
                collapsible={collapsible} projectMail={projectMail}
                tierOf={tierOf} hasAgent={hasAgent} refs={refs} toast={toast}
                /* the row's reference: this folder IS the node's received
                   box, so the token is exact (`@mail:org/node/<nid>/<id>`).
                   The Sent list below passes none — see MailListProps.refOf */
                refOf={(m) => m.id ? refToken({ kind: 'mail', org: slug, box: 'node', node: nid, id: m.id }) : null}
                /* a project takes no turns: its waiting mail waits for a
                   listener to claim it (coordinator 2026-10-19 20:15Z) */
                waitLabel={projectMail ? 'waiting in the project queue' : 'awaiting next turn'}
                jumpTo={jumpTo} jumpSeq={jumpSeq}
                lookup={nodeLookup}
                fileHref={(p) => fileUrl(slug, nid, p)}
                mdBase={() => fileBase(slug, nid)}
                onFocusAgent={onFocusAgent}
                onRetract={onRetract
                  ? (m) => {
                      const id = m.id ?? ''
                      setDropped((d) => [...d, id])
                      // rollback on failure: the sweep above only RELEASES ids
                      // the server no longer lists, so without this a failed
                      // retract hid the mail here while it stayed on the server
                      Promise.resolve(onRetract(m))
                        .then(() => history.acknowledge(id))
                        .catch(() => setDropped((d) => d.filter((x) => x !== id)))
                    }
                  : undefined} />
            // sent-to-user attachments were COPIED into this node's own
            // outbox/ on send (api.py routes them through _agent_send_file),
            // so the same scratch-keyed href serves the Sent folder too
            /* ⚠ NO `lookup` HERE. The Sent rows are copies of mail that lives
               in other boxes, so an exact answer never belongs in this folder
               — the panel above asks, and opens the folder that holds it. It
               hands down the OUTCOME of that question (`askState`) so this
               list does not read an unfinished or failed one as an absence. */
            : <MailList org={slug} boxOwner={nid} delivered={box.sent ?? []} outgoing jumpTo={jumpTo}
                hasMore={history.hasMore} loadingMore={history.loading} onLoadMore={history.loadMore}
                collapsible={collapsible} projectMail={projectMail}
                jumpSeq={jumpSeq} tierOf={tierOf} hasAgent={hasAgent} refs={refs} toast={toast}
                askState={jumpAsk}
                onAskRetry={() => setAskAgain((n) => n + 1)}
                onFocusAgent={onFocusAgent}
                fileHref={(p) => fileUrl(slug, nid, p)}
                mdBase={() => fileBase(slug, nid)} />}
        </>}
      </div>
    </div>
  )
}
export interface MailFoldersProps {
  folder: string
  setFolder: (f: string) => void
  unread: number
  folders?: string[]
  /** provider-themes the inbox count by the mailbox OWNER (absent for the
   *  user's own inbox and the org mailbox, which belong to no provider) */
  tier?: string | null
  /** badges on folders other than the inbox (a project's mail listeners) */
  counts?: Record<string, number>
  /** controls at the strip's end (InboxViewProps.folderTools) */
  tools?: ReactNode
}

export function MailFolders({ folder, setFolder, unread, folders, tier, counts, tools }: MailFoldersProps) {
  return (
    <div className="mail-folders">
      {(folders ?? ['inbox', 'sent']).map((f) => (
        <button key={f} className={folder === f ? 'on' : ''}
          onClick={() => setFolder(f)}>
          {f}{f === 'inbox' && unread > 0
            ? <>{' '}<span className={'tab-count'
                + (tier ? ' prov-' + providerOf(tier) : '')}>{unread}</span></>
            : f !== 'inbox' && (counts?.[f] ?? 0) > 0 ? <>{' '}<span className="tab-count">{counts![f]}</span></>
            : ''}
        </button>
      ))}
      {tools && <div className="mail-folder-tools">{tools}</div>}
    </div>
  )
}
// ✉ on a card — the node's inbox as a modal, the same interface the eye's
// ✉ opens for the user's own inbox.
interface NodeInboxModalProps {
  node: CanvasNode
  slug: string
  close: () => void
  jumpTo?: string | null
  /** the REQUEST's identity: a repeat click on the same target is a new
   *  request, an unrelated repoll is not (`jumpKey`) */
  jumpSeq?: number | null
  onFocusAgent?: (agentId: string) => void
  tierOf?: (id: string) => string | null | undefined
  hasAgent?: (id: string) => boolean
  refs?: { world: RefWorld; onOpen?: (r: ResolvedRef) => void }
  /** the surface's toast, for the row menu's copy confirmations */
  toast?: ToastFn
}

export function NodeInboxModal({ node, slug, close, jumpTo, jumpSeq, onFocusAgent,
  tierOf, hasAgent, refs, toast }: NodeInboxModalProps) {
  return (
    <PinFrame kind={instanceKind('node-inbox', node.id)} restore={{ agent: node.id, generation: node.generation }} title={`${node.id} · mail`} panel="settings wide"
      close={close}>
        <h3 data-copy-agent-name={node.id}><MailIcon fontSize="inherit" /> {node.id} <span className="dim">· mail</span></h3>
        {/* ⚠ A REFERENCE CLOSES THIS MODAL ON THE WAY OUT, as the name beside
            it does. Everything a token can open is UNDER this overlay, so
            following one without closing looks like a click that did nothing.
            The world is untouched; only the handler is wrapped, with one
            argument. */}
        <InboxView slug={slug} nid={node.id} unreadCount={node.mail_pending} jumpTo={jumpTo} jumpSeq={jumpSeq}
          tier={node.tier} toast={toast} collapsible
          tierOf={tierOf} hasAgent={hasAgent}
          refs={refs && {
            world: refs.world,
            onOpen: refs.onOpen && ((r: ResolvedRef) => {
              closeIfCentred(instanceKind('node-inbox', node.id), close, slug); refs.onOpen!(r) }),
          }}
          onFocusAgent={onFocusAgent
            ? (id) => { closeIfCentred(instanceKind('node-inbox', node.id), close, slug); onFocusAgent(id) }
            : undefined} />
        {/* no footer `close` button (user 2026-09-28), as in the user's own
            inbox: Escape, a backdrop click, the title bar's menu and — when
            pinned — its ✕ close it */}
    </PinFrame>
  )
}
// the ORG MAILBOX viewer (user spec): the org's correspondence with the outside
// world — chatq sessions and other orgs — as one chronological thread. Also
// where the user staffs the "client contact" role: grant/revoke org-mailbox
// audiences so chosen sub-agents read and answer outside mail.
interface OrgInboxModalProps {
  inbox: TreePayload['org_inbox'] | undefined
  net?: TreePayload['net']            // F-06: hubs + rosters + status
  map: Map<string, CanvasNode>
  slug: string
  toast: ToastFn
  close: () => void
  /** open AT one hub thread (4.9.0): its mail only. `seq` is the request's identity, as `jumpSeq` is a jump's */
  thread?: { peer: string; name: string; seq: number } | null
  /** open ON the Threads tab (the "N threads" chip under the tile): a request's identity, as `thread.seq` is */
  threadsTabSeq?: number
  /** ...with this agent as the binder of the thread about to be made (the tile's "Open a thread…") */
  newThreadBinder?: string | null
  /** open ON the Feeds tab AT one feed (Mail hub feeds, 4.14.0): a feed mention's click when Hubchat isn't
   *  installed (design 6.1). `seq` is the request's identity */
  feed?: { hub: string; slug: string; seq: number } | null
  /** open ON the Feeds tab (the "N feeds" chip under the tile): a request's identity, as `threadsTabSeq` is */
  feedsTabSeq?: number
  jumpTo?: string | null
  /** the REQUEST's identity: a repeat click on the same target is a new
   *  request, an unrelated repoll is not (`jumpKey`) */
  jumpSeq?: number | null
  /** canonical references in org-mail bodies, forwarded to the lists */
  refs?: { world: RefWorld; onOpen?: (r: ResolvedRef) => void }
  onFocusAgent?: (agentId: string) => void
  /** "Open in org mailbox" on a Hub contact link: this address's mail, filtered
   *  to it, on the folder of the newest mail exchanged with it and that mail
   *  selected. A REQUEST like a jump: a new seq is a new one. */
  party?: { address: string; seq: number } | null
}

const sameAddress = (a: string, b: string) => a.trim().toLowerCase() === b.trim().toLowerCase()
const entryFolder = (e: OrgInboxEntry) => e.dir === 'out' ? 'sent' : 'inbox'

/** One org-mailbox log entry as the row both folders read: received mail
 *  (`dir` in) is a `message` from its peer, sent mail a `reply` to it, with
 *  the org's own sender in `_by`. Listed rows and a lookup by id both come
 *  through here, so a message found outside the loaded window reads exactly
 *  like a listed one. `unread`: the row is past the read mark. */
function orgInboxRow(e: OrgInboxEntry, slug: string, unread: boolean): MailRow {
  return {
    id: e.id, at: e.at, body: e.body, from: e.peer, to: e.peer, _by: e.by, _ours: e.dir === 'out' || undefined, net_hub: e.net_hub, _delivered: e.dir === 'in' ? e.delivered_to : undefined,
    // read by id, an inbound row names its holders' copies and which were read (mailboxviews.ts)
    ...((e as { copies?: unknown }).copies ? { copies: (e as { copies?: unknown }).copies } : {}),
    kind: e.dir === 'in' ? 'message' : 'reply', _wait0: unread,
    // the hub thread it is in (4.9.0); hubthreads.ts `mailRowThread` reads it
    _thread: e.thread ?? undefined,
    _state: e.state, _state_at: e.state_at, _tries: e.tries, _err: e.last_err,
    attachments: e.attachments?.map((a) => ({ ...a, path: a.name })),
    relationship: e.dir === 'in'
      ? 'outside party — addressed to the whole org' : undefined,
    // the quote of what it answers; a bare hub reference (a message this
    // org never had) shows nothing
    reply_to: e.reply_to?.gist ? { id: e.reply_to.id ?? '', kind: 'mail', box: 'org', org: slug,
      from: e.reply_to.from ?? '', at: e.reply_to.at ?? '', gist: e.reply_to.gist } : undefined,
    replies: e.replies,
    reactions: e.reactions,
  }
}

/** the folder an org-mailbox row lists in: the split between Received and Sent */
const orgFolderOf = (m: MailRow) => m.kind === 'reply' ? 'sent' : 'inbox'

/** an outside party of the org mailbox: a hub address is the shared contact link,
 *  anything else is written plain (it came from outside, so no name match is trusted) */
const outsideParty = (id: string) => (id.startsWith('@net:') || id.startsWith('@org:')) ? <HubContactChip address={id} /> : <b>{id}</b>

/** The Sent tab's own "as @org:<slug>": the dim word and the shared org link, after an agent that
 *  acts as the org (the outbox's sender, and each agent of DeliveredTo; USER 2026-10-30
 *  md37bd35d3884 "should say "as @org:xyz" after like in the sent tab"). */
const AsOrg = ({ slug }: { slug: string }) =>
  <span className="org-mail-via"><span className="dim">as </span><HubContactChip address={'@org:' + slug} /></span>

/** The agents a received mail was delivered to, after its sender, in the outbox's recipient
 *  markup (`→ @a as @org:x @b as @org:x`; USER 2026-10-29 ma660da825904). A live agent is the
 *  shared AgentLink. A retired agent, or one removed since, is still named, as an inert
 *  `ref-agent` chip without `ref-ready`: the dim chip every reference to something that cannot
 *  be opened wears. Each is followed by AsOrg, as the Sent tab follows its sender. */
function DeliveredTo({ names, map, slug, onFocus }: {
  names: string[]
  map: ReadonlyMap<string, CanvasNode>
  slug: string
  onFocus?: (id: string) => void
}) {
  return (
    <span className="org-mail-recipient org-mail-delivered"><span className="dim">→ </span>
      {names.map((name) => {
        const node = map.get(name)
        return (
          <span key={name} className="org-mail-delivered-one">
            {node?.state === 'live'
              ? <AgentLink id={name} label={'@' + name} tier={node.tier} onFocus={onFocus} />
              : <AgentLink id={name} label={'@' + name} tier={node?.tier} className="ref-chip ref-agent"
                  why={node ? `@${name} has been retired` : `@${name} is no longer in this org`} />}
            <AsOrg slug={slug} />
          </span>
        )
      })}
    </span>
  )
}

export function OrgInboxModal({ inbox, net, map, slug, toast, close, jumpTo,
  jumpSeq, refs, onFocusAgent, party, thread, threadsTabSeq = 0, newThreadBinder = null, feed = null, feedsTabSeq = 0 }: OrgInboxModalProps) {
  // reworked (user spec 2026-08-05): no blurb, mailservers on their own TAB,
  // holders as bare chips with a drag-to-grant tip
  const [tab, setTab] = useState<'mail' | 'servers' | 'threads' | 'feeds'>(
    feed || feedsTabSeq > 0 ? 'feeds' : threadsTabSeq > 0 && !thread ? 'threads' : 'mail')
  useEffect(() => { if (feedsTabSeq > 0) { setView(null); setTab('feeds') } }, [feedsTabSeq])
  // a feed mention asks for its feed: each click is a request, the window open or not
  useEffect(() => { if (feed) { setView(null); setTab('feeds') } }, [feed?.seq])   // eslint-disable-line react-hooks/exhaustive-deps
  // the fold chip asks for the list of threads: each click is a request, the window open or not
  useEffect(() => { if (threadsTabSeq > 0) { setView(null); setTab('threads') } }, [threadsTabSeq])
  // THE WINDOW AT ONE HUB THREAD (4.9.0). A thread link opens it here (`thread`); the list is then that thread's
  // mail only, read with `?thread=&peer=`. It is never the contact's main conversation and never the tree's
  // preview, and "show all mail" leaves the view.
  const [view, setView] = useState<{ peer: string; name: string } | null>(
    thread ? { peer: thread.peer, name: thread.name } : null)
  const threadSeq = thread?.seq ?? 0, threadPeerAt = thread?.peer ?? '', threadNameAt = thread?.name ?? ''
  useEffect(() => {
    setView(threadPeerAt && threadNameAt ? { peer: threadPeerAt, name: threadNameAt } : null)
    if (threadPeerAt && threadNameAt) setTab('mail')
  }, [threadSeq, threadPeerAt, threadNameAt])
  const viewKey = view ? `${view.peer}/${view.name}` : ''
  // TRANSFERS IS ITS OWN TAB beside inbox and sent (USER 2026-11-25
  // m7202711b8122, placed 09:34Z m1a3bfa49d5b8 "make it a tab next to inbox
  // and sent"), offered while the mailbox has any transfers or it is open
  const [transfers, setTransfers] = useState<TransferSummary>({ total: 0, active: 0 })
  // a jump to an OUTBOUND mail (an agent's @ext:/@org: send) opens on sent
  const [folder, setFolder] = useState(() =>
    jumpTo && (inbox?.entries ?? []).some((e) => e.id === jumpTo
      && e.dir === 'out') ? 'sent' : 'inbox')
  const holders = inbox?.holders ?? []
  const weakLinks = inbox?.weak ?? []
  // a jump to an agent closes this window first when it is the one in the way (outbox sender, delivered-to chips)
  const focusAgent = onFocusAgent
    ? (id: string) => { closeIfCentred('org-inbox', close, slug); onFocusAgent(id) }
    : undefined
  // the rows' transcript entries: this org's agents, not its projects (MailList rowViews)
  const hasOrgAgent = (id: string) => map.has(id)
  const orgTier = (id: string) => map.get(id)?.tier
  // ⚠ THE TREE'S `entries` IS A PREVIEW — the newest few, for the canvas's
  // one-line summary. The real log is fetched HERE, when the panel opens,
  // because it was 105,310 B of an 844 KB tree payload on every 6 s poll for
  // a panel that is usually closed (MEASURED 2026-09-03).
  //
  // ⚠ THE PREVIEW IS THE INITIAL PAINT, NOT A BLANK. `full ?? preview` means
  // opening the panel shows the newest mail immediately and then fills in;
  // it must never show an empty mailbox that has mail in it.
  const [fullState, setFull] = useState<{ rows: OrgInboxEntry[]; total: number; view: string } | null>(null)
  // ⚠ THE ORG LOG IS WINDOWED AT 100, so a reference to an older row landed
  // on 'not in this folder' — a claim about the message made from a slice.
  // One id, asked once, only when that happens.
  //
  // ⚠ THE ANSWER IS AN ORG-MAILBOX ENTRY, NOT A MAIL ROW. The engine answers an
  // org-box lookup with the entry GET org_inbox lists ({dir, peer, by}), so it
  // is mapped exactly as a listed row is. Cast instead, it had no `from` or
  // `to`, and reading it called the sender renderer with nothing: the neoja
  // org's Received tab stopped the whole frontend (user bug 2026-10-29).
  const orgLookup = useCallback(
    (id: string) => getMailById(slug, 'org', id)
      .then((r) => r.mail ? orgInboxRow(r.mail as unknown as OrgInboxEntry, slug, false) : null),
    [slug])
  const [loadErr, setLoadErr] = useState<string | null>(null)
  const [reload, setReload] = useState(0)
  // ⚠ LIVE: THE SUMMARY IS THE SIGNAL. The user's and agents' mailboxes read
  // the live record feed; the org mailbox's live part is this summary (newest
  // rows with their delivery marks, total, unread), which the feed (or, without
  // it, the ws-driven tree refresh) keeps current. The log used to be fetched
  // only when the panel opened, so an arrival or a send showed after a reopen
  // (USER 2026-11-26 15:05:32Z m553423f79f7e). Read it again whenever the
  // summary MOVES; a new tree object with the same summary reads nothing.
  const liveKey = JSON.stringify([inbox?.total ?? null, inbox?.unread ?? null,
    (inbox?.entries ?? []).map((e) => [e.id, e.state ?? null, e.tries ?? null])])
  useEffect(() => {
    let dead = false          // a close mid-flight must not set state
    setLoadErr(null)
    getOrgInbox(slug, viewKey ? view : null)
      .then((r) => { if (!dead) setFull({ rows: r.entries, total: r.total, view: viewKey }) })
      .catch((e: Error) => { if (!dead) setLoadErr(e.message || 'failed') })
    return () => { dead = true }
    // `view` is read through `viewKey`, its identity
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [slug, reload, liveKey, viewKey])
  // the fetched list of THIS view only: the whole log's rows are not a thread's, nor a thread's the whole log's
  const full = fullState && fullState.view === viewKey ? fullState : null
  // ⚠ A THREAD'S VIEW NEVER SHOWS THE PREVIEW: the tree's newest rows are mail of any conversation
  const entries = full?.rows ?? (view ? [] : inbox?.entries ?? [])
  // a thread the org does not have says so instead of showing an empty list (`threadViewState`)
  // (the org's whole list of threads is read for it: the feed holds only the open, linked ones, and a closed
  // thread nobody is linked to is still a thread the org has)
  const [viewAll, setViewAll] = useState<{ key: string; list: HubThread[] | null } | null>(null)
  // Read again for every request to open a thread (`threadSeq`: the same reference clicked again is a new
  // request) and whenever the feed's threads change, and never answered from the reading before: a thread that
  // went since must not read as available from an old list (review 2026-12-04, measured by threads-astra).
  const viewFeedSig = threadsSig(inbox?.threads)
  useEffect(() => {
    setViewAll(null)
    if (!viewKey) return
    let dead = false
    getOrgThreads(slug)
      .then((r) => { if (!dead) setViewAll({ key: viewKey, list: r.threads }) })
      .catch(() => { if (!dead) setViewAll({ key: viewKey, list: null }) })
    return () => { dead = true }
  }, [slug, viewKey, threadSeq, viewFeedSig])
  const viewList = viewAll && viewAll.key === viewKey ? viewAll : null
  const viewState = view
    ? threadViewState(viewList?.list ?? hubThreadsOf(slug)?.list ?? [], threadsKnown(inbox), Boolean(viewList?.list),
        Boolean(viewList && !viewList.list), view.peer, view.name)
    : 'ready'
  // ⚠ LOG LENGTH, never `entries.length`. `entries` is a TAIL of the log
  // whose length now CHANGES mid-session — the preview first, the fetched
  // rows a moment later — so every count and every boundary below is kept in
  // log coordinates and converted at the point of use. Deriving any of them
  // from the rendered slice would silently move the unread line when the
  // fetch landed.
  const logLen = full?.total ?? (view ? entries.length : inbox?.total ?? entries.length)
  const hubsVisible = (net?.hubs ?? []).some((h) => !h.hidden)
  // Mail hub feeds (4.14.0): an engine that knows feeds lists them, `[]` when there are none; an older one leaves
  // the field out, and then there is no Feeds tab
  const feedsKnown = Array.isArray(inbox?.feeds)
  // the org mailbox tracks read state as ONE high-water mark over the log — the
  // tail beyond it renders as unread; any read action clears the whole mark
  //
  // ⚠ These rows come from the TREE payload (a prop), which refreshes on a 6 s
  // heartbeat — so the mark used to sit there for seconds after the read POST
  // had already returned (user bug 2026-08-07, same shape as the user inbox's).
  // `ackLen` is a LOCAL high-water: everything that existed when the read
  // landed is read, whatever the prop still says. Stored as a LENGTH, not a
  // count — a count would subtract against a later `unread` that had grown
  // with new arrivals and silently mark genuinely-new mail read. Set only
  // when the POST RESOLVES (D-089: never arm state on a failed write), and
  // monotone: max() with the server's own mark, so it can only ever agree
  // sooner, never disagree.
  //
  // ⚠ `ackLen` IS A LOG LENGTH, NOT A ROW COUNT, since 2026-09-03. It used to
  // be `entries.length` at the moment of the read, which was the same thing
  // only because `entries` was always the whole (capped) log. Now the panel
  // opens on a 3-row preview and fills in, so a read acked during that window
  // would have stored 3 and then re-marked ninety-odd rows unread the instant
  // the fetch landed — the exact bug this mechanism exists to prevent.
  const [ackLen, setAckLen] = useState(0)
  // the first UNREAD position, in log coordinates
  const unreadFrom = Math.max(logLen - (inbox?.unread ?? 0), ackLen)
  // …converted to an index into the rendered tail. Equivalent to the old
  // expression whenever `entries` is the whole log, and correct when it is
  // not — row `i` sits at log index `logLen - entries.length + i`.
  // A THREAD'S LIST IS NOT IN LOG COORDINATES: the mark is one high-water mark over the whole log, and a thread's
  // rows are a selection of it, so none of them is drawn unread by it (review 2026-12-04, OT-14)
  const readFrom = view ? entries.length : unreadFrom - logLen + entries.length
  const rows: MailRow[] = entries.map((e, i) => orgInboxRow(e, slug, i >= readFrom))
  const inn = rows.filter((r) => orgFolderOf(r) === 'inbox')
  const out = rows.filter((r) => orgFolderOf(r) === 'sent')
  // THE ADDRESS VIEW. The newest LOADED mail exchanged with the address picks
  // the folder and the selection: the preview first, then the fetched log, so
  // a mail only the log holds still lands when it arrives. The filter is set
  // once per request; the two folders are one list, so it holds in both, and
  // once edited it is the reader's own filter.
  let partyHit: OrgInboxEntry | undefined
  if (party) for (let i = entries.length - 1; i >= 0 && !partyHit; i--) {
    if (sameAddress(entries[i]!.peer, party.address)) partyHit = entries[i]
  }
  const partyKey = party ? `${party.seq}:${partyHit?.id ?? ''}` : null
  const partyApplied = useRef<string | null>(null)
  const [partyFilter, setPartyFilter] = useState<{ text: string; seq: number } | null>(null)
  useEffect(() => {
    if (!party || !partyKey || partyApplied.current === partyKey) return
    const fresh = !partyApplied.current?.startsWith(`${party.seq}:`)
    partyApplied.current = partyKey
    setTab('mail')
    setFolder(partyHit ? entryFolder(partyHit) : 'inbox')
    if (fresh) setPartyFilter({ text: party.address, seq: party.seq })
  }, [partyKey])   // eslint-disable-line react-hooks/exhaustive-deps
  // the selection goes to the folder that holds the mail, never the other one
  const partyJump = party && partyHit && entryFolder(partyHit) === folder
    ? { id: partyHit.id, seq: party.seq } : null
  // ⚠ A JUMP BELONGS TO THE FOLDER THAT HOLDS ITS MESSAGE, AND THE PANEL
  // DECIDES WHICH: a list knows only its own window. Both folders are one
  // MailList instance, so a jump handed to whichever folder was open went
  // with the reader into the other one, and Received, which does not hold a
  // Sent message, looked it up and read it as received mail (the neoja org's
  // crash, user bug 2026-10-29). A message's folder is its direction: the
  // loaded log's row says, else the lookup's answer (`onFound`); until one
  // does, the open folder asks. The panel moves there ONCE per request, so a
  // reader who then picks the other folder is not pulled back, and the jump
  // waits in its own folder for their return.
  const jumpRequest = jumpTo ? jumpKey(jumpTo, jumpSeq) : null
  const [answered, setAnswered] = useState<{ request: string; folder: string } | null>(null)
  const listed = jumpTo ? rows.find((r) => r.id === jumpTo) : undefined
  const jumpFolder = listed ? orgFolderOf(listed)
    : answered && answered.request === jumpRequest ? answered.folder : null
  const placed = useRef<string | null>(null)
  useEffect(() => {
    if (!jumpRequest || !jumpFolder || placed.current === jumpRequest) return
    placed.current = jumpRequest
    setFolder(jumpFolder)
  }, [jumpRequest, jumpFolder])
  const jumpHere = jumpFolder === null || jumpFolder === folder ? jumpTo : null
  const onFound = (m: MailRow) => {
    if (jumpRequest) setAnswered({ request: jumpRequest, folder: orgFolderOf(m) })
  }
  // the address view's selection, else a link's jump, each only in the
  // folder that holds its mail
  const listJump = partyJump?.id ?? jumpHere
  const listJumpSeq = partyJump ? partyJump.seq : jumpSeq
  const markRead = () => {
    if (!inbox?.unread) return
    const len = logLen                  // captured BEFORE the round trip
    return orgInboxRead(slug).then(() => setAckLen((n) => Math.max(n, len)))
      .catch(() => {})                  // a failed write arms nothing (D-089)
  }
  // F-06: the @net: delivery ladder — a clock queued, the mark Hubchat's tick
  // shows (USER 2026-10-29 m019c9500d23a "A6 use the clock") · ✓ sent (hub
  // custody) · ✓✓ delivered · ✓✓ read (green). "Delivered, not yet read"
  // is the diagnostic that matters (peer down/busy) — the tooltip says it
  // plainly. Like Hubchat's ticks, each mark is an image named by its tooltip.
  const glyph = (m: MailRow) => {
    if (!m._state) return null
    // §10: a queued row whose wire tries keep failing says so — the ⚠ and
    // its reason were previously trapped in net_spool where nothing reads
    // Mail hub 2.6.0: refused because of a block, both ways; never retried
    if (m._state === 'failed') {
      const why = `not delivered — ${m._err ?? 'refused by the hub'}`
      return <span className="net-state stuck" role="img" aria-label={why}
        title={why}> <BlockIcon fontSize="inherit" /></span>
    }
    if (m._state === 'queued' && m._err) {
      const failing = `delivery failing (${m._tries ?? '?'} tries) — ${m._err}. `
        + 'Retries continue; a stale address fails forever — check the '
        + 'recipient on the mailservers tab'
      return <span className="net-state stuck" role="img" aria-label={failing}
        title={failing}> ⚠</span>
    }
    const g = m._state === 'queued' ? <ScheduleIcon fontSize="inherit" />
      : m._state === 'sent' ? '✓' : '✓✓'
    const tip = m._state === 'queued' ? 'queued — not yet at the hub'
      : m._state === 'sent' ? 'at the hub — the peer has not fetched it yet'
      : m._state === 'delivered'
        ? `delivered ${fmtShort(m._state_at)} — no agent has read it yet`
        : 'read — a peer agent\'s turn consumed it'
    return <span className={'net-state' + (m._state === 'read' ? ' read' : '')}
      role="img" aria-label={tip} title={tip}> {g}</span>
  }
  return (
    <PinFrame kind="org-inbox" title="The org mailbox" panel="settings wide"
      close={close}>
        <h3><PublicIcon fontSize="inherit" /> The org mailbox</h3>
        {(hubsVisible || threadsKnown(inbox) || feedsKnown) && (
          <div className="adv-tabs">
            <button className={'adv-tab' + (tab === 'mail' ? ' on' : '')}
              onClick={() => setTab('mail')}>mail</button>
            {/* hub threads (4.9.0): only an engine that lists threads has the tab (hubthreads.ts threadsKnown) */}
            {threadsKnown(inbox) && (
              <button className={'adv-tab' + (tab === 'threads' ? ' on' : '')}
                onClick={() => setTab('threads')}>threads</button>
            )}
            {/* Mail hub feeds (4.14.0; design 6.5): only an engine that lists feeds has the tab */}
            {feedsKnown && (
              <button className={'adv-tab' + (tab === 'feeds' ? ' on' : '')}
                onClick={() => setTab('feeds')}>feeds</button>
            )}
            {hubsVisible && (
              <button className={'adv-tab' + (tab === 'servers' ? ' on' : '')}
                onClick={() => setTab('servers')}>mailservers</button>
            )}
          </div>
        )}
        {tab === 'feeds' && feedsKnown ? (
          <OrgFeedsTab slug={slug} inbox={inbox} net={net} nodes={[...map.values()]} toast={toast}
            onFocusAgent={focusAgent} open={feed} />
        ) : tab === 'threads' ? (
          <OrgThreadsTab slug={slug} inbox={inbox} net={net} nodes={[...map.values()]} toast={toast}
            onFocusAgent={focusAgent} newBinder={newThreadBinder} newBinderSeq={threadsTabSeq} />
        ) : tab === 'mail' ? (<>
          {view && (() => {
            const viewRow = (viewList?.list ?? hubThreadsOf(slug)?.list ?? []).find((t) => sameThread(t, view.peer, view.name))
            const picWhy = viewRow ? threadPictureWhyNot(viewRow, net?.hubs ?? null) : null
            return (
              <div className="org-thread-view org-thread-banner" role="status">
                <span className="field-label">showing the thread</span>
                <ThreadLink org={slug} peer={view.peer} name={view.name} />
                <span className="dim">with</span>
                <HubContactChip address={threadPeer(view.peer)} thread={view.name} />
                {viewState === 'absent' && <span className="dim" role="status">this thread is unavailable</span>}
                {viewState === 'ready' && (
                  <button type="button" className="org-thread-pic-action" disabled={!!picWhy}
                    title={picWhy ?? (viewRow?.picture?.sha256 ? 'Change thread picture' : 'Set thread picture')}
                    onClick={() => openThreadPictureEditor({ org: slug, peer: view.peer, name: view.name })}>
                    {viewRow?.picture?.sha256 ? 'change picture' : 'set picture'}
                  </button>
                )}
                <button type="button" className="org-thread-all" onClick={() => setView(null)}>show all mail</button>
              </div>
            )
          })()}
          <div className="org-audience-holders">
            <AudienceHolderRows ids={holders} nodes={map}
              foldLabel="org mailbox audience holders" alert audienceTarget={EXTERN}
              onRemove={(h) => audienceAction(slug, 'revoke', h, EXTERN)
                .then(() => toast([`org-mailbox audience for ${h} rescinded`]))
                .catch((e: Error) => toast([`error: ${e.message}`]))} />
            <AudienceHolderRows ids={weakLinks} nodes={map} label="weak links"
              foldLabel="weak links to the org mailbox" audienceTarget={EXTERN_WEAK} acting={inbox?.acting}
              onRemove={(h) => audienceAction(slug, 'revoke', h, EXTERN_WEAK)
                .then(() => toast([`weak link for ${h} rescinded`]))
                .catch((e: Error) => toast([`error: ${e.message}`]))} />
            {/* hub threads (4.9.0): the open threads that have a binder or a weak link, each the one thread link
                (click: this window at that thread; right-click: the thread's menu); the Threads tab lists all.
                THREADS-TODO(orgtree-desktop): fold a long row as AudienceHolderRows folds its chips. */}
            {threadChips(inbox).threads.length > 0 && (
              // labelled and laid out as the two rows of holders above it are (AudienceHolderRows)
              <div className="org-thread-chips" aria-label="threads">
                <div className="field-label">threads</div>
                <div className="org-thread-view">
                  {threadChips(inbox).threads.map((t) => (
                    <ThreadLink key={`${t.peer}/${t.name}`} org={slug} peer={t.peer} name={t.name} />
                  ))}
                </div>
              </div>
            )}
            <span className="dim" style={{ fontSize: 11.5 }}>
              {holders.length === 0
                ? 'inbound mail auto-grants the senior top-level agent — or drag an agent or a project onto the mailbox to choose who gets it'
                : 'agents read and answer outside mail, and a project queues each message as a job — drag an agent or a project onto the mailbox to add one'}
              {/* D-125 ④: granting stays drag-only by explicit ruling — the
                  tap path was offered and not taken, so the compact gap is
                  SURFACED here rather than papered over */}
              {isMobile && ' (dragging needs the desktop view)'}
            </span>
          </div>
          {/* the SAME webmail interface as every other inbox (user ruling) —
              folders + list + reading pane; only the outbound sender
              attribution differs */}
          <div className="mailwrap">
            <MailFolders folder={folder} setFolder={setFolder}
              unread={inn.filter((r) => r._wait0).length}
              folders={transfers.total > 0 || folder === 'transfers' ? ['inbox', 'sent', 'transfers'] : undefined}
              counts={{ transfers: transfers.active }} />
            {/* mounted on every folder: it keeps polling and feeds the badge */}
            <div className="mail-transfers-pane" hidden={folder !== 'transfers'}>
              <TransferPanel slug={slug} tab={{ visible: folder === 'transfers' }} onSummary={setTransfers} />
            </div>
            {/* ⚠ THE MAILBOX IS NEVER SILENTLY SHORT. The list below shows
                the tree's preview until the full log arrives, so a slow
                fetch reads as "the newest few, still loading" rather than
                as a mailbox that lost its history. A FAILED fetch says so
                and offers a retry — the one outcome that must never look
                like an empty inbox. */}
            {loadErr !== null && (
              <div className="mailload err" role="alert">
                showing the newest {entries.length} only — the rest of the
                mailbox could not be loaded ({loadErr}){' '}
                <button className="linkish"
                  onClick={() => setReload((n) => n + 1)}>retry</button>
              </div>
            )}
            {loadErr === null && full === null && logLen > entries.length && (
              <div className="mailload" role="status">
                loading {logLen - entries.length} older message
                {logLen - entries.length === 1 ? '' : 's'}…
              </div>
            )}
            <div className="mailpane" hidden={folder === 'transfers'}>
              {folder === 'inbox'
                ? <MailList org={slug} pending={inn.filter((r) => r._wait0)}
                    collapsible
                    delivered={inn.filter((r) => !r._wait0)}
                    waitLabel="unread" onRead={markRead} jumpTo={listJump}
                    jumpSeq={listJumpSeq} filterRequest={partyFilter} refs={refs} lookup={orgLookup} onFound={onFound} toast={toast}
                    onFocusAgent={focusAgent} hasAgent={hasOrgAgent} tierOf={orgTier}
                    refOf={(m) => m.id ? refToken({ kind: 'mail', org: slug, box: 'org', id: m.id }) : null}
                    /* ⚠ AN INCOMING ORG-MAILBOX SENDER IS EXTERNAL BY
                       PROVENANCE, AND A NAME MATCH IS NOT EVIDENCE OTHERWISE.
                       These rows came from OUTSIDE this org, so the peer is an
                       outside party even when it spells itself exactly like
                       one of our agents — an external `luna-reserve` is not
                       our `luna-reserve`, and resolving against `map` would
                       hand it our agent's model chip and a jump into our tree.
                       Hub addresses (@net:/@org:) render as hub contact links.
                       (The OUTGOING side below differs:
                       `_by` is recorded locally as the agent that sent, so it
                       stays eligible.) */
                    rowSender={outsideParty}
                    sender={(id, m) => m?._delivered?.length
                      /* delivered to (user spec): "@sender → @agent @agent", the outbox's line the other way round */
                      ? <span className="org-mail-attribution">{outsideParty(id)}
                          <DeliveredTo names={m._delivered} map={map} slug={slug} onFocus={focusAgent} /></span>
                      : outsideParty(id)} />
                : <MailList org={slug} delivered={out} outgoing compoundHeader jumpTo={listJump}
                    collapsible
                    jumpSeq={listJumpSeq} filterRequest={partyFilter} refs={refs} lookup={orgLookup} onFound={onFound} toast={toast}
                    onFocusAgent={focusAgent} hasAgent={hasOrgAgent} tierOf={orgTier}
                    rowMark={glyph}
                    /* the list row names the RECIPIENT only — the pane's
                       "@agent as @org → @recipient" line is three identities
                       and does not belong in a row. */
                    rowSender={(id) => (id.startsWith('@net:') || id.startsWith('@org:')) ? <HubContactChip address={id} /> : <b>{id}</b>}
                    sender={(id, m) => {
                      const byIsLocalAgent = Boolean(m?._by && map.has(m._by))
                      return (
                        /* outbound attribution (user spec): @agent as @org → @recipient.
                            The @org identity is the shared org link (audit #41), as the recipient's chip. */
                        <span className="org-mail-attribution">
                            {byIsLocalAgent ? (
                              <AgentLink id={m!._by!} label={'@' + m!._by!}
                                tier={map.get(m!._by!)?.tier}
                                onFocus={focusAgent} />
                            ) : (
                              // not an agent of this org — the sigil and the
                              // recorded text, with nothing inferred
                              <span>{m?._by ? `@${m._by}` : '@?'}</span>
                            )}
                          <AsOrg slug={slug} />
                          <span className="org-mail-recipient"><span className="dim">→ </span>
                            {(id.startsWith('@net:') || id.startsWith('@org:')) ? <HubContactChip address={id} /> : <b>{id}</b>}
                            {m && glyph(m)}
                          </span>
                        </span>
                      )
                    }} />}
            </div>
          </div>
        </>) : (
          <NetSection net={net} slug={slug} lockKey={JSON.stringify(inbox?.lockdown ?? null)} feeds={inbox?.feeds} />
        )}
    </PinFrame>
  )
}

// ---- F-06: every mailserver, its status, and all clients on each ----
// A client's presence wears the Connections lists' dot (USER 2026-10-29
// m4c84e393768e "thought the gray dot meant offline"): a green dot online, a
// hollow grey ring offline (m019c9500d23a), never a filled grey bullet.
// Each hub's contacts are the shared ConnectionList with the org's block × (USER 2026-11-25 21:49:37Z m8ee22829e340).
/** a hub without the org's feeds */
const NO_HUB_FEEDS: HubFeed[] = []

function NetSection({ net, slug, lockKey, feeds }: { net?: TreePayload['net']; slug: string
  /** the tree's lockdown summary: a change made elsewhere (org settings, an agent) reads the lockdown again */
  lockKey?: string
  /** Mail hub feeds (4.14.0; design 6.4): the org's feeds, each a row of its own hub's list */
  feeds?: readonly HubFeed[] }) {
  const [err, setErr] = useState<string | null>(null)
  const hubsKey = JSON.stringify((net?.hubs ?? []).map((h) => [h.blocks, h.blocked_by, h.locked]))
  // Mail hub 2.6.0: blocking, for the whole org (user 2026-11-24); the row's red × blocks at once
  const blocks = useOrgBlocks(slug, hubsKey, setErr)
  // Mail hub 2.6.0 lockdown (USER 2026-11-25 13:26Z): the org's own allow list; null on an engine without it
  const [lockdown, setLockdown] = useState<NetLockdown | null>(null)
  useEffect(() => {
    let live = true
    getNetLockdown(slug).then((l) => { if (live && l && Array.isArray(l.allow)) setLockdown(l) }).catch(() => {})
    return () => { live = false }
  }, [slug, hubsKey, lockKey])
  const lockChange = (change: Parameters<typeof setNetLockdown>[1]) =>
    setNetLockdown(slug, change).then((l) => { setLockdown(l); setErr(null) })
      .catch((e: unknown) => setErr(e instanceof Error ? e.message : String(e)))
  const feedsByHub = new Map<string, HubFeed[]>()
  for (const f of feeds ?? []) if (!f.gone) feedsByHub.set(f.hub, [...(feedsByHub.get(f.hub) ?? []), f])
  const hubFeedsHere = (hub: string): HubFeed[] => feedsByHub.get(hub) ?? NO_HUB_FEEDS
  const unblock = (address: string) => <UnblockCheck title={`Unblock @net:${address}`} onClick={() => blocks.change(address, false)} />
  return (
    <div className="oi-net">
      {net?.slug && <div className="dim" style={{ paddingBottom: 4 }}>
        this org is <b>{net.slug}</b></div>}
      {(net?.hubs ?? []).filter((h) => !h.hidden).map((h) => (
        <div key={h.id} className="oi-hub">
          <div className="oi-hub-head">
            <span className={'oi-dot' + (h.connected ? ' ok' : '')} title={hubDotTitle(h)} />
            <b>{h.name || 'unnamed hub'}</b>
            <span className="dim mono-sm">{h.address}</span>
            <span className="dim">
              {h.connected ? `connected · hub version ${h.version || 'unknown'}` : h.enabled
                ? (h.error ? `retrying — ${h.error}` : 'connecting…')
                : 'disabled'}
              {h.queued > 0 ? ` · ${h.queued} queued outbound` : ''}
            </span>
            {(h.stuck ?? 0) > 0 && (
              <span className="oi-stuck" title={h.stuck_err}>
                ⚠ {h.stuck} failing — {h.stuck_err}
              </span>
            )}
          </div>
          {(h.roster.length > 0 || hubFeedsHere(h.id).length > 0) && <div className="pad-s">
            <ConnectionList rows={h.roster} recent={NO_RECENCY} label={`Connections on ${h.name || h.address}`} {...hubListControls(h, blocks)}
              feeds={hubFeedsHere(h.id)} hubName={h.name || h.address} />
          </div>}
          {h.connected && !h.roster.length && !hubFeedsHere(h.id).length &&
            <div className="dim pad-s">no other orgs on this hub yet</div>}
          {h.connected && h.blocks === undefined && h.version &&
            <div className="dim pad-s">this mail hub needs an update before it can block contacts</div>}
        </div>
      ))}
      {((blocks.blocks?.blocked.length ?? 0) > 0 || (blocks.blocks?.blocked_by.length ?? 0) > 0) && (
        <div className="oi-hub">
          <div className="oi-hub-head"><BlockIcon fontSize="inherit" /> <b>blocked contacts</b></div>
          {blocks.blocks!.blocked.map((b) => (
            <div key={b.address} className="oi-peer">
              <HubContactChip address={'@net:' + b.address} />
              <span className="dim"> blocked by {b.set_by === '@user' ? 'you' : '@' + b.set_by}{b.reason ? ' — ' + b.reason : ''}</span>
              {unblock(b.address)}
            </div>
          ))}
          {blocks.blocks!.blocked_by.map((a) => (
            <div key={'by:' + a} className="oi-peer">
              <HubContactChip address={'@net:' + a} />
              <span className="dim"> has blocked this org: no messages either way</span>
            </div>
          ))}
        </div>
      )}
      {lockdown && <LockdownPanel slug={slug} lockdown={lockdown} change={lockChange} hubs={net?.hubs ?? []} blocks={blocks} />}
      {err && <div className="oi-stuck">{err}</div>}
    </div>
  )
}
import { InviteCard, isInviteFile } from './invitecard'
import { MediaCard, mediaFormat } from './media'
import { attachmentOnlyBody } from './attachonly'
