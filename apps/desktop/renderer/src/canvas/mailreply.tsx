import { plainMd } from './markdownmath'
import { getDocument } from '../api'
import { PassageQuotes } from './selectionpreview'
import type { PassageQuote } from './selectionpreview'
import type { SelectionSnapshot } from '../replySelection'
import { replyContext, MAX_REPLY_QUOTE } from '../eventReply'
import type { ReplyContext } from '../eventReply'
import { decodeEventRow, record } from '../events/decode'
import { eventReference } from '../events/card'
import { fmtFull } from '../timefmt'
import { ReplyIcon } from '../icons'
import { useAgentNavRegistry } from './agentnav'
import { copyToClipboard, useCopyFeedback } from './contextmenu'
import type { ContextMenuHandle, MenuEntry } from './contextmenu'
import { MAIL_COPY_FAILED, fetchMailRowForCopy, resolveFullMailCopyText } from './copytext'
import { senderMenuAction } from './objectactions'
import { ReplyPreview, ReplyPreviewDisclosure, ReplyPreviewFrame, useReplyPassage } from './replypreview'
import { RefChip, resolveRef } from './reflinks'
import type { RefWorld, ResolvedRef } from './reflinks'
import type { TypedRef } from './workrefs'
import { usePresentationTitle } from './presentationtitle'
import { refNames, refTarget } from './refnames'
import { objectNavProps, useObjectNavRegistry } from './objectnav'

interface ReplyRow { reply_to?: unknown; replies?: unknown[]; ev?: unknown }

/** Reply snapshots predate transcript-event references and are still what
 * mailbox, presentation and docket replies store. Never infer an identity
 * from a quoted title/body, or guess which mailbox contains an old message. */
export function recordedMailReply(row: ReplyRow, org: string) {
  const snapshot = record(row.reply_to) ? row.reply_to : null
  const decoded = decodeEventRow(row, 'operator')
  const event = decoded.kind === 'known' ? decoded.event : null
  const linked = event && ['reply.mail', 'reply.document', 'reply.docket'].includes(event.variant)
  if (!snapshot && !linked) return null
  const text = (value: unknown) => typeof value === 'string' ? value : ''
  const quote = event?.variant === 'reply.mail' ? event.quote : null
  const id = text(snapshot?.id)
  let ref: TypedRef | null = linked ? eventReference(event, org) : null
  if (!ref && id) {
    const targetOrg = text(snapshot?.org) || org
    if (snapshot?.kind === 'work_item') ref = { kind: 'item', org: targetOrg, id }
    else if (snapshot?.kind === 'document') ref = { kind: 'doc', org: targetOrg, id }
    else if (snapshot?.kind === 'mail') {
      const box = snapshot.box
      if (box === 'user' || box === 'org') ref = { kind: 'mail', org: targetOrg, id, box }
      else if (box === 'node' && text(snapshot.node)) ref = { kind: 'mail', org: targetOrg, id, box, node: text(snapshot.node) }
    }
  }
  const title = event?.object && 'title' in event.object ? event.object.title : ''
  const kind = text(snapshot?.kind) || (event?.variant === 'reply.mail' ? 'mail'
    : event?.variant === 'reply.document' ? 'document'
    : event?.variant === 'reply.docket' ? 'work_item' : '')
  return {
    ref,
    /** the reply is a typed event whose own card header already draws `ref`
     *  as its object chip (events/card.tsx ObjectLabel): the quote does not
     *  draw it a second time (USER 2026-11-02 m0a48d522be9c restyle) */
    linked: Boolean(linked),
    id,
    kind,
    body: text(snapshot?.body),
    title: text(snapshot?.title) || title,
    from: text(snapshot?.from) || quote?.from || '',
    at: text(snapshot?.at) || quote?.at || '',
    gist: (text(snapshot?.gist) || text(snapshot?.quoted_context) || quote?.gist || title).slice(0, MAX_REPLY_QUOTE),
  }
}

const isUserSender = (from: string | undefined): boolean => from === 'user' || from === '@user'

function buildMailReplyMenu(
  anchor: HTMLElement,
  org: string,
  reply: NonNullable<ReturnType<typeof recordedMailReply>>,
  target: ResolvedRef | null,
  activate: (() => void) | undefined,
  nodeNav: ReturnType<typeof useAgentNavRegistry>,
  toast: ReturnType<typeof useCopyFeedback>,
  openUserInbox?: () => void,
  plainUser = false,
): MenuEntry[] {
  const fallbackText = reply.body || reply.gist || ''
  const isDoc = target?.ref.kind === 'doc' || reply.ref?.kind === 'doc' || reply.kind === 'document'
  const isItem = target?.ref.kind === 'item' || reply.ref?.kind === 'item' || reply.kind === 'work_item'
  const mailId = !isDoc && !isItem ? (reply.ref?.id || reply.id) : ''
  const docId = isDoc ? (reply.ref?.id || reply.id) : ''
  const canCopy = Boolean(fallbackText.trim() !== '' || mailId || docId)

  const copyContents = () => {
    const done = (text: string) => {
      if (!text.trim()) {
        toast?.(['could not copy — message is empty'])
        return
      }
      void copyToClipboard(anchor, text).then(ok => toast?.([
        ok ? 'copied the message' : 'could not copy — clipboard unavailable',
      ]))
    }
    if (docId) {
      const docOrg = reply.ref?.org || org
      void getDocument(docOrg, docId)
        .then(d => done(d.body || fallbackText))
        .catch(() => done(fallbackText))
      return
    }
    if (mailId) {
      const mailOrg = reply.ref?.org || org
      const box = reply.ref?.kind === 'mail' ? reply.ref.box : undefined
      const node = reply.ref?.kind === 'mail' ? reply.ref.node
        : (reply.from && !reply.from.startsWith('@') ? reply.from : undefined)
      void resolveFullMailCopyText(
        { id: mailId, body: fallbackText, truncated: true },
        (id, chunk) => fetchMailRowForCopy(mailOrg, id, { box, node, chunk }),
        'operator',
      ).then(done).catch(() => toast?.([MAIL_COPY_FAILED]))
      return
    }
    done(fallbackText)
  }

  const from = reply.from
  const agentId = from.replace(/^@/, '')
  const navEntries = from && !from.startsWith('@') && from !== 'user' && agentId
    ? (nodeNav?.current?.(agentId, anchor) ?? []) : []
  // on a surface that shows the quoted mail itself (the user's chats) a quote of the user's own message
  // has no Sender entry: the user is no agent, and "Open inbox" there is the panel the reader is in
  const senderEntry = plainUser && isUserSender(from) ? undefined : senderMenuAction(anchor, from || undefined, navEntries, toast, openUserInbox)
  const openLabel = isDoc ? 'Open presentation' : isItem ? 'Open details' : 'Open mail'
  return [
    { label: 'Copy contents', disabled: !canCopy, onSelect: copyContents },
    ...(senderEntry ? [senderEntry] : []),
    ...(activate ? ['sep' as const, { label: openLabel, onSelect: activate }] : []),
  ]
}

/** A SURFACE THAT SHOWS THE QUOTED MAIL ITSELF finds it there (the user's
 *  chats: USER 2026-11-24 m463138266d06 "when i click that reply it links to
 *  your inbox, not jumping to the message i sent here in this chat", and
 *  me65c2c6116dc "it says original unavailable when the message i replied to
 *  is right there"). Given the quoted mail's id and sender it returns what a
 *  click does, or null when the mail is not this surface's to show; `elsewhere`
 *  is what the click would have done without it (absent when nothing).
 *  ⚠ The id alone decides: a quote's stored mailbox (`box`) says where the
 *  SENDER's copy lives, and an older snapshot has none at all, which is why
 *  the reference could not be resolved while the mail was on screen. */
export type LocateMail = (id: string, from: string, elsewhere?: () => void) => (() => void) | null

/** One reply renderer for pending desk mail, settled mail and mailbox panes. */
export function MailReplyPreview({ row, org, world, onOpen, replyAvailable, onLocateReply, locateMail, describeMail }: {
  row: ReplyRow; org: string; world?: RefWorld | null; onOpen?: (ref: ResolvedRef) => void
  replyAvailable?: (reply: ReplyContext) => boolean; onLocateReply?: (reply: ReplyContext) => void
  locateMail?: LocateMail
  /** what a quoted mail the surface holds is about (its files, for a picture-only message): a quote whose
   *  stored text is empty says that instead of calling the message gone */
  describeMail?: (id: string) => string
}) {
  const toast = useCopyFeedback()
  const nodeNav = useAgentNavRegistry()
  const objectNav = useObjectNavRegistry()
  const chatPassage = useReplyPassage()
  /** the passage a stored reply quotes, or null when it answers a whole message or item */
  const passageOf = (one: ReplyRow): PassageQuote | null => {
    const chat = replyContext(one.reply_to)
    if (chat) return chat.selection ? chatPassage(chat, { onLocate: () => onLocateReply?.(chat) }) : null
    const stored = record(one.reply_to) ? one.reply_to : null, reply = recordedMailReply(one, org)
    const snapshot = stored && record(stored.selection) && stored.selection.version === 1 && typeof stored.selection.excerpt === 'string'
      && record(stored.selection.selector) ? stored.selection as unknown as SelectionSnapshot : null
    if (!snapshot || !reply?.id || !['mail', 'document', 'work_item'].includes(reply.kind)) return null
    const target = reply.ref ? resolveRef(reply.ref, world ?? { org, handles: new Set() }) : null
    const open = target?.outcome === 'ready' && onOpen ? () => onOpen(target) : undefined
    const home = reply.ref?.org ?? org
    return { snapshot,
      target: reply.kind === 'work_item' ? { kind: 'work_item', org: home, slug: reply.id } : { kind: reply.kind as 'mail' | 'document', org: home, id: reply.id },
      ...(reply.kind === 'mail' ? { sender: reply.from || undefined } : { title: reply.title || undefined }),
      onLocate: (reply.kind === 'mail' && locateMail ? locateMail(reply.id, reply.from, open) : null) ?? open }
  }
  if (row.replies?.length) {
    const replies = row.replies.slice(0, 50).map(reply_to => ({ reply_to }))
    const whole = replies.filter(one => !passageOf(one)), passages = replies.map(passageOf).filter(p => p !== null)
    return <>
      <ReplyPreviewDisclosure count={whole.length}>{visible => <>
        {whole.slice(0, visible).map((one, i) =>
          <MailReplyPreview key={i} row={one} org={org} world={world} onOpen={onOpen}
            replyAvailable={replyAvailable} onLocateReply={onLocateReply} locateMail={locateMail} describeMail={describeMail} />)}
      </>}</ReplyPreviewDisclosure>
      <PassageQuotes quotes={passages} />
    </>
  }
  const passage = passageOf(row)
  if (passage) return <PassageQuotes quotes={[passage]} />
  const chat = replyContext(row.reply_to)
  const reply = recordedMailReply(row, org)
  if (chat) return <ReplyPreview reply={chat} sender={chat.sender || reply?.from || undefined}
    available={Boolean(replyAvailable?.(chat))}
    onLocate={() => onLocateReply?.(chat)} />
  if (!reply) return null
  const target = reply.ref ? resolveRef(reply.ref, world ?? { org, handles: new Set() }) : null
  // the mail this quotes, when it quotes a mail: found on the surface itself first
  const quotedMail = reply.ref ? (reply.ref.kind === 'mail' ? reply.ref.id : '')
    : !reply.kind || reply.kind === 'mail' ? reply.id : ''
  const here = quotedMail && locateMail
    ? locateMail(quotedMail, reply.from, target?.outcome === 'ready' && onOpen ? () => onOpen(target) : undefined) : null
  if(target?.ref.kind==='doc')return <PresentationReply reply={reply} target={target} world={world??{org}} onOpen={onOpen}/>
  const unavailable = here ? undefined : target?.outcome === 'absent'
    ? 'Reply to a message or item that is no longer available; quoted context is retained.'
    : !target || target.outcome !== 'ready' || !onOpen
      ? 'Original unavailable here; quoted context is retained.' : undefined
  const activate=here ?? (target?.outcome==='ready'&&onOpen?()=>onOpen(target):undefined)
  const onOpenMenu = (anchor: HTMLElement, opening: number, menu: ContextMenuHandle) => {
    const mailId = reply.ref?.kind === 'mail' ? reply.ref.id : (!reply.ref ? reply.id : '')
    if (!reply.from && mailId) {
      const mailOrg = reply.ref?.org || org
      const box = reply.ref?.kind === 'mail' ? reply.ref.box : undefined
      const node = reply.ref?.kind === 'mail' ? reply.ref.node : undefined
      void fetchMailRowForCopy(mailOrg, mailId, { box, node }).then(m => {
        if (!m?.from) return
        const agentId = m.from.replace(/^@/, '')
        const navEntries = !m.from.startsWith('@') && m.from !== 'user' && agentId
          ? (nodeNav?.current?.(agentId, anchor) ?? []) : []
        const entry = locateMail && isUserSender(m.from) ? undefined : senderMenuAction(anchor, m.from, navEntries, toast, objectNav?.openUserInbox)
        if (entry) menu.append(entry, opening)
      }).catch(() => {})
    }
  }
  return <ReplyPreviewFrame label="Reply context" unavailable={unavailable} onActivate={activate}
    actionTitle={here ? 'Show the message this answers' : activate?target!.why:unavailable}
    menuEntries={anchor => buildMailReplyMenu(anchor, org, reply, target, activate, nodeNav, toast, objectNav?.openUserInbox, !!locateMail)}
    onOpenMenu={onOpenMenu}
    action={<>
    <ReplyIcon fontSize="inherit" aria-hidden="true" />
    <span>In reply to{reply.from ? ` ${reply.from}` : ''}{reply.at ? ` · ${fmtFull(reply.at)}` : ''}</span>
    {/* found on this surface, the quote itself is the way there: a chip that cannot open says nothing */}
    {target && !reply.linked && (!here || target.outcome === 'ready') && <RefChip r={target} onOpen={here ? () => here() : onOpen} />}
  </>}>
    <blockquote>{plainMd(reply.gist) || (quotedMail && describeMail?.(quotedMail)) || textlessQuote(org, reply.ref, target)}</blockquote>
  </ReplyPreviewFrame>
}

/** A QUOTE WITH NO TEXT (the engine keeps only a gist of the quoted body, and a picture-only message has none) whose mail
 *  the surface does not hold: the engine's by-id lookup, the one a mail link names itself by (mailrefs.ts), decides it. A
 *  mail it finds is named by its files, or said to have had no text; only a mail it does not find is gone (coordinator
 *  mdedfdf43fe8a, after @rig-sol-b found a picture older than the loaded chat still called gone). While the lookup is
 *  still out, or failed, nothing says the message is gone either. */
function textlessQuote(org: string, ref: TypedRef | null | undefined, target: ResolvedRef | null): string {
  const gone = 'Reply to a message that is no longer available.'
  if (ref?.kind !== 'mail' || !target || target.outcome === 'absent') return gone
  const row = refNames.row(ref.org || org, 'mail', refTarget(ref)) as { attachments?: { name?: string }[] } | undefined
  const files = row?.attachments ?? []
  return files.length ? (files.length === 1 ? files[0]!.name || 'a file' : `${files.length} files`) : 'A message with no text.'
}

function PresentationReply({reply,target,world,onOpen}:{reply:NonNullable<ReturnType<typeof recordedMailReply>>;target:ResolvedRef;world:RefWorld;onOpen?: (ref:ResolvedRef)=>void}){
  const toast = useCopyFeedback()
  const nodeNav = useAgentNavRegistry()
  const objectNav = useObjectNavRegistry()
  const title=usePresentationTitle(target.ref.org,target.ref.id,world,reply.title)
  const activate=title.ready&&target.outcome==='ready'&&onOpen?()=>onOpen({...target,label:title.label,why:title.why}):undefined
  return <ReplyPreviewFrame label="Reply context" onActivate={activate} actionTitle={title.why}
    menuEntries={anchor => buildMailReplyMenu(anchor, world.org, reply, target, activate, nodeNav, toast, objectNav?.openUserInbox)}
    unavailable={!title.ready?title.why:!activate?'Original unavailable here; quoted context is retained.':undefined} action={<>
      <ReplyIcon fontSize="inherit" aria-hidden="true"/>
      <span>In reply to{reply.from?` ${reply.from}`:''}{reply.at?` · ${fmtFull(reply.at)}`:''}</span>
      {reply.linked?null:activate?<button type="button" {...objectNavProps('document', target.ref.id, target.ref.org)} className="reply-preview-jump reply-presentation-link" title={title.why}
        onClick={e=>{e.stopPropagation();activate()}}><span>{title.label}</span></button>
        :<span className="reply-presentation-link" title={title.why}>{title.label}</span>}
    </>}>
    <blockquote>{plainMd(reply.gist)||'Retained presentation reply context.'}</blockquote>
  </ReplyPreviewFrame>
}
