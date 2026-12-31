import { plainMd } from './markdownmath'
import { PassageQuotes } from './selectionpreview'
import type { PassageQuote } from './selectionpreview'
import { cloneElement, createContext, isValidElement, useContext, useLayoutEffect, useRef, useState } from 'react'
import type { ReactNode, Ref } from 'react'
import { createPortal } from 'react-dom'
import { getDocument } from '../api'
import type { ReplyContext } from '../eventReply'
import { useAgentNavRegistry } from './agentnav'
import { copyToClipboard, ObjectMenuBoundary, useContextMenu, useCopyFeedback } from './contextmenu'
import type { ContextMenuHandle, MenuEntry } from './contextmenu'
import { MAIL_COPY_FAILED, fetchMailRowForCopy, isMailByReferencePreview, mailRowNeedsFullFetch, resolveFullMailCopyText } from './copytext'
import type { CopyableMailRow } from './copytext'
import { senderMenuAction } from './objectactions'
import { objectNavProps, useObjectNavRegistry } from './objectnav'
import { ReplyIcon } from '../icons'
import { fmtFull } from '../timefmt'
import { usePresentationTitle } from './presentationtitle'
import { assistantQuote, replySourceCopyText, replySourceMailRow, replySourceSender } from './replysource'
import type { ReplySource } from './replysource'
import { ObjectReplyDraft } from './composerobjects'

/** The loaded conversation resolves exact reply snapshots, never text or a
 * newer revision of the same assistant message. Other surfaces keep quotes. */
const ReplySources = createContext<((reply: ReplyContext) => ReactNode) | null>(null)
export const ReplySourceProvider = ReplySources.Provider

/** Hubchat's multi-reply fold (src/lib/replies.ts foldAt): up to three
 *  targets show whole, a longer list its first two before "and N more". */
export const replyFoldAt = (n: number): number => n > 3 ? 2 : n

/** Hubchat's multi-reply disclosure, shared by the composer and sent previews
 * (UX symmetry #37): a long list shows its first two and "and N more", which
 * reveals every exact target and stays open, as Hubchat's does. `counted` (the
 * composer) heads two or more targets with Hubchat's own count line,
 * "Replying to N messages" (src/components/Composer.tsx), so the count is
 * explicit folded, expanded and after a removal (@rig-sol-b's C4 bounce,
 * md1ebaea68c37); a sent preview has none, as Hubchat's sent message has
 * none. The caller keeps its identity keys, 50-target bound and removes. */
export function ReplyPreviewDisclosure({ count, counted = false, children }: {
  count: number; counted?: boolean; children: (visible: number) => ReactNode
}) {
  const [expanded, setExpanded] = useState(false)
  const fold = replyFoldAt(count), folded = !expanded && fold < count
  return <>
    {counted && count > 1 && <div className="dim reply-disclosure-count" role="status">Replying to {count} messages</div>}
    {children(folded ? fold : count)}
    {folded && <button type="button" className="link reply-disclosure"
      onClick={() => setExpanded(true)}>and {count - fold} more</button>}
  </>
}

/** The same annotation frame for transcript references and stored mail snapshots. */
export function ReplyPreviewFrame({ label, action, onRemove, children, unavailable, onActivate, actionTitle, menuEntries, onOpenMenu, frameRef, floatRemove }: {
  label: string; action: ReactNode; frameRef?: Ref<HTMLElement>; floatRemove?: boolean; onRemove?: () => void; children: ReactNode; unavailable?: string
  onActivate?:()=>void; actionTitle?:string
  menuEntries?: MenuEntry[] | ((anchor: HTMLElement) => MenuEntry[])
  onOpenMenu?: (anchor: HTMLElement, opening: number, menu: ContextMenuHandle) => void
}) {
  const menu = useContextMenu()
  return <aside ref={frameRef} className={'reply-preview' + (onRemove ? ' reply-preview-composing' : '')} aria-label={label}
    role={onActivate?'link':undefined} tabIndex={onActivate?0:undefined} title={actionTitle}
    onClick={onActivate?e=>{
      if(e.defaultPrevented||e.button!==0)return
      const nested=(e.target as Element).closest?.('a,button,input,select,textarea,summary,[role="button"],[role="link"],[contenteditable="true"]')
      if(nested&&nested!==e.currentTarget)return
      if(e.currentTarget.ownerDocument.getSelection()?.toString())return
      e.stopPropagation();onActivate()
    }:undefined}
    onKeyDown={onActivate?e=>{
      if(e.target===e.currentTarget&&(e.key==='Enter'||e.key===' ')){e.preventDefault();e.stopPropagation();onActivate()}
    }:undefined}
    onContextMenu={menuEntries ? e => {
      const anchor = e.currentTarget
      const opening = menu.open(e, () => typeof menuEntries === 'function' ? menuEntries(anchor) : menuEntries, anchor)
      e.stopPropagation()
      if (opening !== undefined) onOpenMenu?.(anchor, opening, menu)
    } : e => e.stopPropagation()}>
    {(action || (onRemove && !floatRemove)) && <div className="reply-preview-head">
      {action}
      {onRemove && !floatRemove && <button type="button" aria-label="Remove reply" onClick={onRemove}>×</button>}
    </div>}
    {onRemove && floatRemove && <button type="button" className="reply-preview-remove" aria-label="Remove reply" onClick={onRemove}>×</button>}
    {children}
    {unavailable && <span className="dim">{unavailable}</span>}
    {menu.node}
  </aside>
}

/** A reply's passage as the shared quote. Its author is the one it was picked with, or the loaded message's. */
export function useReplyPassage(): (reply: ReplyContext, extra?: Partial<PassageQuote>) => PassageQuote {
  const resolve = useContext(ReplySources)
  return (reply, extra) => {
    const source = resolve?.(reply)
    const loaded = isValidElement<{ source?: ReplySource }>(source) ? source.props.source : undefined
    return {
      target: reply.workItemId ? { kind: 'work_item', org: reply.org, slug: reply.workItemId }
        : reply.docId ? { kind: 'document', org: reply.org, id: reply.docId }
        : { source_event_ref: { org: reply.org, agent: reply.agent, generation: reply.generation, eventId: reply.eventId },
          ...(reply.mailId ? { mail_id: reply.mailId } : {}) },
      snapshot: reply.selection!, sender: replySourceSender(loaded, reply), ...extra,
    }
  }
}

/** The replies of a chat that quote a passage, in one block (canvas/selectionpreview.tsx). */
export function ReplyPassages({ replies, onLocate, onRemove, onClear, titleOf, sender }: {
  replies: ReplyContext[]; onLocate: (reply: ReplyContext) => void; onRemove?: (reply: ReplyContext) => void; onClear?: () => void
  titleOf?: (docId: string) => string | undefined; sender?: string
}) {
  const passage = useReplyPassage()
  return <PassageQuotes onClear={onClear} quotes={replies.map(r => passage(r, { ...(sender ? { sender } : {}),
    title: r.docId ? titleOf?.(r.docId) : undefined, onLocate: () => onLocate(r), ...(onRemove ? { onRemove: () => onRemove(r) } : {}) }))} />
}

export function ReplyPreview({ reply, available, onLocate, onRemove, presentationTitle, sender: senderProp }: {
  reply: ReplyContext; available: boolean; onLocate: () => void; onRemove?: () => void
  presentationTitle?: string; sender?: string
}) {
  if (reply.selection) return <ReplyPassages replies={[reply]} onLocate={onLocate} onRemove={onRemove} titleOf={() => presentationTitle} sender={senderProp} />
  if (reply.workItemId) return <ObjectReplyDraft target={{ kind: 'work_item', org: reply.org, id: reply.workItemId, title: reply.quote }} onRemove={onRemove} />
  return <EventReplyPreview reply={reply} available={available} onLocate={onLocate} onRemove={onRemove} presentationTitle={presentationTitle} sender={senderProp} />
}

function EventReplyPreview({ reply, available, onLocate, onRemove, presentationTitle, sender: senderProp }: {
  reply: ReplyContext; available: boolean; onLocate: () => void; onRemove?: () => void
  presentationTitle?: string; sender?: string
}) {
  // Composer, pending and sent replies share one annotation layout. Only
  // the composer supplies onRemove; read-only previews retain navigation.
  const resolve = useContext(ReplySources)
  const source = resolve?.(reply)
  const sourceData = isValidElement<{ source?: ReplySource }>(source) ? source.props.source : undefined
  const toast = useCopyFeedback()
  const nodeNav = useAgentNavRegistry()
  const objectNav = useObjectNavRegistry()
  const doc=usePresentationTitle(reply.org,reply.docId&&available?reply.docId:undefined,
    presentationTitle&&reply.docId?{org:reply.org,docs:new Map([[reply.docId,presentationTitle]])}:undefined)
  const reachable=available&&(!reply.docId||doc.ready)
  const actionTitle=reply.docId?doc.why:available?'Jump to the original message':'Original event is not in this loaded conversation'

  // With a loaded source the jump link rides in the quoted block's own header
  // row, at its right end (USER 2026-11-03 m3db1ac4251e4), instead of a line
  // above it, in the composer too (the draft's x then floats alone at the
  // block's top right corner). The header is the source card's
  // (`.reply-source-meta` or `.event-head`); a slot is appended to it and
  // the link portalled in. A quote with no header of its own keeps the link
  // (and a draft its x) in the block's head row.
  const frameRef = useRef<HTMLElement>(null)
  const [slot, setSlot] = useState<HTMLElement | null>(null)
  // an agent's own message is quoted in the MAIL reply's frame (head + clamped text): no card header to carry the link
  const agentQuote = assistantQuote(sourceData)
  const cardQuote = Boolean(source) && !agentQuote
  const inline = cardQuote && Boolean(reply.docId)
  useLayoutEffect(() => {
    const header = inline ? frameRef.current?.querySelector<HTMLElement>(
      '.reply-preview-content .reply-source-meta, .reply-preview-content .event-head') : null
    if (!header) { setSlot(null); return }
    let el = [...header.children].find(c => c.classList.contains('reply-jump-slot')) as HTMLElement | undefined
    if (!el) {
      el = header.ownerDocument.createElement('span')
      el.className = 'reply-jump-slot'
      header.appendChild(el)
    }
    setSlot(el)
  })
  useLayoutEffect(() => () => { slot?.remove() }, [slot])

  const mailId = reply.mailId
    || (reply.eventId.startsWith('mail:') ? reply.eventId.slice(5) : undefined)
    || (sourceData?.kind === 'mail' ? sourceData.mail.id ?? undefined : undefined)
  const mailRow = replySourceMailRow(sourceData, mailId)
  const syncSender = senderProp || replySourceSender(sourceData, reply)
  const immediateText = sourceData ? (replySourceCopyText(sourceData, 'operator') || reply.quote || '') : (reply.quote || '')
  const needsMailFetch = Boolean(mailId && (!sourceData || isMailByReferencePreview(immediateText) || (mailRow && mailRowNeedsFullFetch(mailRow))))
  const needsDocFetch = Boolean(reply.docId && !sourceData)
  const canCopy = Boolean(immediateText.trim() !== '' || needsMailFetch || needsDocFetch)

  const copyContents = (anchor: HTMLElement) => {
    const done = (text: string) => {
      if (!text.trim()) {
        toast?.(['could not copy — message is empty'])
        return
      }
      void copyToClipboard(anchor, text).then(ok => toast?.([
        ok ? 'copied the message' : 'could not copy — clipboard unavailable',
      ]))
    }
    if (reply.docId) {
      void getDocument(reply.org, reply.docId)
        .then(d => done(d.body || immediateText))
        .catch(() => done(immediateText))
      return
    }
    if (needsMailFetch && mailId) {
      const baseRow: CopyableMailRow = mailRow && mailRowNeedsFullFetch(mailRow) ? mailRow : {
        ...(mailRow ?? {}),
        id: mailId,
        body: immediateText,
        truncated: true,
      }
      void resolveFullMailCopyText(
        baseRow,
        (id, chunk) => fetchMailRowForCopy(reply.org, id, { box: 'node', node: reply.agent, chunk }),
        'operator',
      ).then(done).catch(() => toast?.([MAIL_COPY_FAILED]))
      return
    }
    done(immediateText)
  }

  const buildMenu = (anchor: HTMLElement): MenuEntry[] => {
    const agentId = syncSender?.replace(/^@/, '')
    const navEntries = syncSender && !syncSender.startsWith('@') && syncSender !== 'user' && agentId
      ? (nodeNav?.current?.(agentId, anchor) ?? []) : []
    const senderEntry = senderMenuAction(anchor, syncSender, navEntries, toast, objectNav?.openUserInbox)
    return [
      { label: 'Copy contents', disabled: !canCopy, onSelect: () => copyContents(anchor) },
      ...(senderEntry ? [senderEntry] : []),
      ...(reachable ? ['sep' as const, { label: reply.docId ? 'Open presentation' : 'Jump to message', onSelect: onLocate }] : []),
    ]
  }

  const onOpenMenu = (anchor: HTMLElement, opening: number, menu: ContextMenuHandle) => {
    if (!syncSender && mailId) {
      void fetchMailRowForCopy(reply.org, mailId, { box: 'node', node: reply.agent }).then(m => {
        if (!m?.from) return
        const agentId = m.from.replace(/^@/, '')
        const navEntries = !m.from.startsWith('@') && m.from !== 'user' && agentId
          ? (nodeNav?.current?.(agentId, anchor) ?? []) : []
        const entry = senderMenuAction(anchor, m.from, navEntries, toast, objectNav?.openUserInbox)
        if (entry) menu.append(entry, opening)
      }).catch(() => {})
    }
  }

  // There is NO "jump to message" label (USER 2026-11-04 m9decb4fe3b0d: "the whole reply inline is a jump"): the frame itself is
  // the link (role=link, tab stop, Enter/Space, pointer + hover cue). Only a presentation reply keeps its titled link.
  const jump = !reply.docId ? null : <button className="reply-preview-jump ref-chip ref-message ref-ready reply-presentation-link" type="button" onClick={onLocate} disabled={!reachable}
        {...(reachable ? objectNavProps('document', reply.docId, reply.org) : {})}
        aria-label={doc.label} title={actionTitle}>
        <ReplyIcon className="reply-preview-jump-icon" aria-hidden="true" focusable="false" fontSize="inherit" />
        <span>{doc.label}</span>
      </button>
  if (agentQuote && isValidElement<{ bare?: boolean }>(source)) {
    return <ReplyPreviewFrame label="Replying to chat event" onRemove={onRemove} frameRef={frameRef}
      onActivate={reachable ? onLocate : undefined} actionTitle={actionTitle}
      menuEntries={buildMenu} onOpenMenu={onOpenMenu}
      unavailable={!available ? 'Original event is not visible in this conversation.' : undefined}
      action={<>
        <ReplyIcon fontSize="inherit" aria-hidden="true" />
        <span>In reply to{reply.agent ? ` ${reply.agent}` : ''}{agentQuote.at ? ` · ${fmtFull(agentQuote.at)}` : ''}</span>
        {jump}
      </>}>
      <blockquote><ObjectMenuBoundary role="region" aria-label="Referenced event">{cloneElement(source, { bare: true })}</ObjectMenuBoundary></blockquote>
    </ReplyPreviewFrame>
  }
  return <ReplyPreviewFrame label="Replying to chat event" onRemove={onRemove} frameRef={frameRef} floatRemove={Boolean(slot) || (cardQuote && !reply.docId)}
    onActivate={reachable?onLocate:undefined} actionTitle={actionTitle}
    menuEntries={buildMenu} onOpenMenu={onOpenMenu}
    unavailable={reply.docId?(!doc.ready?doc.why:undefined):!available ? (source ? 'Original event is not visible in this conversation.'
      : 'Original event unavailable here; quoted context is retained.') : undefined}
    action={slot ? null : jump}>
    {slot && createPortal(jump, slot)}
    {source ? <ObjectMenuBoundary className="reply-preview-content" role="region" aria-label="Referenced event" tabIndex={0}>{source}</ObjectMenuBoundary>
      : <blockquote>{plainMd(reply.quote) || '(event without visible text)'}</blockquote>}
  </ReplyPreviewFrame>
}
