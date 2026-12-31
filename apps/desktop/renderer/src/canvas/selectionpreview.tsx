// canvas/selectionpreview.tsx — the quote of a reply to a selected passage, before and after sending (USER 2026-12-31 "Build it
// as shown"). It wears the normal reply's frame: what is quoted in plain words, then the passage. Several passages share one
// block, one line each, as Hubchat's reply bar does. The text around a passage is still captured and sent; it is not drawn.
import { useContext, useLayoutEffect, useRef, useState } from 'react'
import { useSurfaceDocument } from '../popout'
import { TranscriptSelectionContext, requestSelectionLocation } from './selectionlocation'
import { readReplySource } from '../api'
import type { SelectionDraft, SourceIdentity, SelectionSnapshot } from '../replySelection'
import { ReplyPreviewFrame, replyFoldAt } from './replypreview'
import { passageLine, passageText } from './passagetext'
import { usePresentationTitle } from './presentationtitle'
import { useRefNames } from './refnames'
import { isUserName } from './usermention'
import { ReplyIcon } from '../icons'

/** One quoted passage. `sender` (who wrote the message) and `title` (a presentation's recorded one) are for display only. */
export interface PassageQuote {
  target: SourceIdentity; snapshot: SelectionSnapshot; sender?: string; title?: string
  onRemove?: () => void; onLocate?: () => void
}
const OPEN = 'Show this passage where it is'
const orgOf = (target: SourceIdentity) => typeof target === 'string' ? '' : 'source_event_ref' in target ? target.source_event_ref.org : target.org
const passageKey = (q: PassageQuote) => JSON.stringify([q.target, q.snapshot.selector])

/** What a passage is quoted from, as people name it; never a source part's internal name. */
function useQuotedFrom({ target, snapshot, sender, title }: PassageQuote): string {
  const org = orgOf(target), object = typeof target === 'object' && 'kind' in target ? target : null
  const docId = object && object.kind !== 'mail' && 'id' in object ? object.id : undefined
  const doc = usePresentationTitle(org, docId, undefined, title), names = useRefNames(org)
  if (docId) return doc.ready ? doc.label : title || 'a presentation'
  if (object && 'slug' in object) {
    const name = names({ kind: 'item', org, id: object.slug })
    return name?.outcome === 'ready' && name.label ? `ticket “${name.label}”` : 'a ticket'
  }
  const event = typeof target === 'object' && 'source_event_ref' in target ? target : null, part = snapshot.selector.part
  if (event && part === 'thinking') return `${event.source_event_ref.agent}’s thoughts`
  if (event && part.startsWith('tool.')) return `${event.source_event_ref.agent}’s tool details`
  if (sender) return `${isUserName(sender) || sender === '@user' ? '@user' : sender}’s message`
  return event && !event.mail_id ? `${event.source_event_ref.agent}’s chat` : 'a message'
}

/** A click compares the saved passage with its source and opens it there. It says something only when it cannot. */
function usePassageCheck({ target, snapshot, onLocate }: PassageQuote): { open?: () => void; note: string } {
  const surfaceDocument = useSurfaceDocument()
  const [note, setNote] = useState('')
  const checking = useRef(false)
  const desk = useContext(TranscriptSelectionContext)
  const org = orgOf(target)
  if (!org) return { note }
  return { note, open: () => {
    if (checking.current) return
    checking.current = true
    const { projection: _projection, unit: _unit, expected_sha256: _hash, start: _start, end: _end, ...part } = snapshot.selector
    void readReplySource(org, target, part, { selection: snapshot }).then(current => {
      const at = current.location
      const found = at?.state === 'exact' || at?.state === 'relocated'
      setNote(found ? '' : at?.state === 'changed' ? 'This text has changed since it was quoted.' : 'The original is no longer available.')
      if (found && at.start !== undefined && at.end !== undefined) {
        requestSelectionLocation(surfaceDocument, target, part, current.sha256, at.start, at.end, desk)
        onLocate?.()
      }
    }).catch(() => setNote('Couldn’t check the original. Try again.')).finally(() => { checking.current = false })
  } }
}

function OnePassage({ quote }: { quote: PassageQuote }) {
  const from = useQuotedFrom(quote)
  const { open, note } = usePassageCheck(quote)
  const text = useRef<HTMLQuoteElement>(null)
  const [whole, setWhole] = useState(false)
  const [long, setLong] = useState(false)
  // "Show all" only while the three lines cut something off, at whatever width the desk has
  useLayoutEffect(() => {
    const el = text.current
    if (!el || whole) return
    const measure = () => setLong(el.scrollHeight > el.clientHeight + 1)
    measure()
    const Observer = el.ownerDocument.defaultView?.ResizeObserver
    if (!Observer) return
    const watch = new Observer(measure)
    watch.observe(el)
    return () => watch.disconnect()
  }, [whole, quote.snapshot.excerpt])
  return <ReplyPreviewFrame label={quote.onRemove ? 'Replying to a passage' : 'Quoted passage'} onRemove={quote.onRemove}
    onActivate={open} actionTitle={open ? OPEN : undefined}
    action={<><ReplyIcon fontSize="inherit" aria-hidden="true" /><span className="passage-from" title={from}>Quoted from <b>{from}</b></span></>}>
    <blockquote ref={text} className={'selection-excerpt' + (whole ? ' whole' : '')}>{passageText(quote.snapshot)}</blockquote>
    {(long || whole) && <button type="button" className="link reply-disclosure" aria-expanded={whole} onClick={() => setWhole(!whole)}>
      {whole ? 'Show less' : 'Show all'}</button>}
    <span className="dim passage-note" role="status">{note}</span>
  </ReplyPreviewFrame>
}

function PassageRow({ quote, named }: { quote: PassageQuote; named: boolean }) {
  const from = useQuotedFrom(quote)
  const { open, note } = usePassageCheck(quote)
  const words = <>
    {named && <><b className="passage-source" title={from}>{from}</b>{': '}</>}
    <span className="selection-excerpt">{passageLine(quote.snapshot)}</span>
  </>
  return <div className="passage-row">
    {open ? <button type="button" className="passage-text" title={OPEN} onClick={open}>{words}</button> : <span className="passage-text">{words}</span>}
    {quote.onRemove && <button type="button" className="reply-preview-remove" aria-label="Remove passage" title="Remove this passage"
      onClick={quote.onRemove}>×</button>}
    <span className="dim passage-note" role="status">{note}</span>
  </div>
}

function SeveralPassages({ quotes, onClear, all }: { quotes: PassageQuote[]; onClear?: () => void; all?: boolean }) {
  const [expanded, setExpanded] = useState(!!all)
  const from = useQuotedFrom(quotes[0]!)
  const source = (q: PassageQuote) => JSON.stringify([q.target, q.snapshot.selector.part.split('.')[0]])
  const same = quotes.every(q => source(q) === source(quotes[0]!))
  const shown = expanded ? quotes.length : replyFoldAt(quotes.length)
  return <ReplyPreviewFrame label={onClear ? 'Replying to passages' : 'Quoted passages'} action={<>
    <ReplyIcon fontSize="inherit" aria-hidden="true" />
    <span className="passage-from" title={same ? from : undefined}>
      {same ? <>{quotes.length} passages quoted from <b>{from}</b></> : `${quotes.length} quoted passages`}</span>
    {onClear && <button type="button" className="link reply-disclosure passage-clear" onClick={onClear}>Clear all</button>}
  </>}>
    <div className="passage-list">
      {quotes.slice(0, shown).map(q => <PassageRow key={passageKey(q)} quote={q} named={!same} />)}
      {shown < quotes.length && <button type="button" className="link reply-disclosure" onClick={() => setExpanded(true)}>and {quotes.length - shown} more</button>}
    </div>
  </ReplyPreviewFrame>
}

/** Every surface's quoted passages: one as a normal reply's quote, several in one block. `all` starts unfolded. */
export function PassageQuotes({ quotes, onClear, all }: { quotes: PassageQuote[]; onClear?: () => void; all?: boolean }) {
  if (!quotes.length) return null
  return quotes.length === 1 ? <OnePassage key={passageKey(quotes[0]!)} quote={quotes[0]!} />
    : <SeveralPassages quotes={quotes} onClear={onClear} all={all} />
}

export function SelectionDrafts({ selections, onRemove, onClear }: { selections: SelectionDraft[]; onRemove: (index: number) => void; onClear: () => void }) {
  return selections.length ? <div className="selection-drafts">
    <PassageQuotes onClear={onClear} quotes={selections.map((s, index) => ({ target: s.target, snapshot: s.snapshot, sender: s.sender,
      onRemove: () => onRemove(index) }))} />
  </div> : null
}
