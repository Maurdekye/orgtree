import { Fragment, useLayoutEffect, useRef, useState } from 'react'
import { flushSync } from 'react-dom'
import type { ReactNode } from 'react'
import type { Segment } from '../generated/events'
import { HUMAN_HIDDEN_VARIANTS } from '../generated/events'
import type { ChatMessage } from '../types'
import { decodeEventRow, record } from './decode'
import { isSegments } from './wire'
import { projectEvent } from './project'
import { isSystemNotice } from '../canvas/shared'
import { changeText } from './change'
import { projectNotice } from './projectnotice'

/** `change`: a change notice's line (events/change.ts), for the folded run's tooltip */
export interface SystemEntry { key: string; system: boolean; label: string; restart?: boolean; change?: string }
const hidden = new Set<string>(HUMAN_HIDDEN_VARIANTS)
const prompts = new Set(['ordinary.question', 'ask.routed', 'access.scope_requested',
  'access.audience_requested', 'docket.review_seat_requested'])

/** Same passive SYSTEM-only rule as the inbox. Notice-segment rows omit
 * envelope sender/delivery; only their validated event supplies authorship.
 * Unknown notice rows have no proven sender and remain visible. */
export function systemEntry(row: unknown, passiveContainer = false): Omit<SystemEntry, 'key'> {
  if (!record(row)) return { system: false, label: '' }
  const decoded = decodeEventRow(row, 'operator')
  const event = decoded.kind === 'known' ? decoded.event : null
  const waiting = !!(row._ask || row._wait || row.ask || row.approval)
    || row.kind === 'question' || (event && prompts.has(event.variant))
  const tools = Array.isArray(row.tools) && row.tools.length > 0
  const from = typeof row.from === 'string' ? row.from
    : event?.engine_authored ? '@system' : ''
  const change = event && changeText(event)
  return {
    system: !waiting && !tools && !row.cmd_out && !(event && projectNotice(event, from))
      && isSystemNotice({ id: '', from, kind: typeof row.kind === 'string' ? row.kind : 'message', ev: event,
        notice: typeof row.notice === 'boolean' ? row.notice : passiveContainer ? true : undefined,
        body: '', at: '' }),
    label: event ? projectEvent(event, from).title : 'System notice',
    ...(change ? { change } : {}),
    restart: event?.variant === 'context.drive_restart_interrupted' || event?.variant === 'runtime.restart_notice',
  }
}

/** Mail id survives pending -> delivering -> transcript carrier changes. */
export function noticeMailKey(row: unknown): string | undefined {
  return record(row) && typeof row.id === 'string' && row.id ? `notice-mail/${row.id}` : undefined
}

export interface SegmentEntry extends SystemEntry { segment: Segment; mailKey?: string }
/** Flatten presentation only, retaining row order and each original wire row. */
export function segmentEntries(segments: Segment[]): SegmentEntry[] {
  return segments.flatMap((segment, i): SegmentEntry[] => {
    if (segment.kind === 'mail' || segment.kind === 'notices') return segment.rows.map((row, j) => ({
      key: `${i}/${'id' in row && row.id ? row.id : j}`,
      mailKey: segment.kind === 'mail' ? noticeMailKey(row) : undefined,
      ...systemEntry(row, segment.kind === 'notices'),
      segment: { ...segment, rows: [row] } as Segment,
    }))
    if (segment.kind === 'text') return [{ key: String(i), system: false, label: '', segment }]
    const row = 'event' in segment ? { ev: segment.event, text: segment.text } : { text: segment.text }
    const decoded = decodeEventRow(row, 'operator')
    if (decoded.kind === 'known' && hidden.has(decoded.event.variant)) return []
    return [{ key: String(i), ...systemEntry(row), segment }]
  })
}

export interface TranscriptEntry extends SystemEntry { message: ChatMessage; sourceIndex: number; first: boolean }
export function transcriptEntries(messages: ChatMessage[], offset = 0): TranscriptEntry[] {
  return messages.flatMap((message, index): TranscriptEntry[] => {
    const sourceIndex = index + offset
    const key = String(message.assistant_id ?? message.native_event_id ?? message.row_id
      ?? message.event_id ?? message.seq ?? sourceIndex)
    if (message.role === 'user' && isSegments(message.segments, 'operator')) {
      const parts = segmentEntries(message.segments)
      if (!parts.length && (message.truncated || (message.steered && message.receipt)))
        return [{ key, sourceIndex, first: true, message, system: false, label: '' }]
      // Every card keeps the delivery's counts and finds its own by mail id; the extras
      // sent with them go only with its last mail card that is not a foldable system
      // notice (user 2026-10-27 m10e4ca6d8934, m7c48d80b13f4).
      const shown = parts.map(part => part.segment.kind === 'mail' && !part.system).lastIndexOf(true)
      const countAt = shown >= 0 ? shown : parts.map(part => part.segment.kind === 'mail').lastIndexOf(true)
      const rest = message.tokens && { ...message.tokens, extras: undefined, extra: undefined }
      return parts.map((part, i) => ({ ...part, key: part.system && part.mailKey ? part.mailKey : `${key}/${part.key}`, sourceIndex, first: i === 0,
        message: { ...message, segments: [part.segment],
          truncated: i === parts.length - 1 && message.truncated,
          steered: i === parts.length - 1 && message.steered,
          ...(message.tokens ? { tokens: i === countAt ? message.tokens : rest } : {}) },
      }))
    }
    return [{ key, sourceIndex, first: true, message,
      ...(message.role === 'system' ? systemEntry(message) : { system: false, label: '' }) }]
  })
}

export function systemRuns<T extends SystemEntry>(entries: T[]): [T, ...T[]][] {
  const runs: [T, ...T[]][] = []
  for (const entry of entries) {
    const last = runs[runs.length - 1]
    if (entry.system && last?.[0].system) last.push(entry)
    else runs.push([entry])
  }
  return runs
}

type RevealHandler = (sync: boolean) => boolean
const systemRunExpanders = new WeakMap<HTMLDetailsElement, RevealHandler>()

/** Lightweight semantic placeholder for a collapsed system-notice segment.
 *  Preserves jump anchors ([data-mail-id], [data-reply-event], [data-event-variant]),
 *  timestamps (<time>), and plain searchable text for browser Ctrl+F (beforematch)
 *  without mounting MailMessage/EventCard/RefMdBody/DOMPurify/watchFold trees. */
export function collapsedStubForSegment(segment: Segment, annotation = false): ReactNode {
  if (segment.kind === 'mail') {
    return <>{segment.rows.map((row, j) => {
      const decoded = decodeEventRow(row, 'operator')
      const variant = decoded.kind === 'known' ? decoded.event.variant : undefined
      const id = typeof row.id === 'string' && row.id ? row.id : undefined
      const text = row.body || (decoded.kind === 'known' ? projectEvent(decoded.event, row.from).title : '')
      return <div key={id ?? j} data-system-run-stub=""
        data-mail-id={annotation ? undefined : id}
        data-reply-mail={annotation ? undefined : id}
        data-reply-event={!annotation && id ? `mail:${id}` : undefined}
        data-event-variant={variant}
        data-reply-sender={row.from}
        data-reply-quote={row.body}>
        {row.at && <time>{row.at}</time>}
        {text}
      </div>
    })}</>
  }
  if (segment.kind === 'notices') {
    return <>{segment.rows.map((row, j) => {
      const decoded = decodeEventRow({ ...row, notice: true }, 'operator')
      const variant = decoded.kind === 'known' ? decoded.event.variant : undefined
      const text = row.text || (decoded.kind === 'known' ? projectEvent(decoded.event, '@system').title : '')
      return <div key={j} data-system-run-stub="" data-event-variant={variant}>
        {row.at && <time>{row.at}</time>}
        {text}
      </div>
    })}</>
  }
  const row = 'event' in segment ? { ev: segment.event, text: segment.text } : { text: segment.text }
  const decoded = decodeEventRow(row, 'operator')
  const variant = decoded.kind === 'known' ? decoded.event.variant : undefined
  return <div data-system-run-stub="" data-event-variant={variant}>{segment.text}</div>
}

export function collapsedStubForMessage(message: ChatMessage): ReactNode {
  if (message.role === 'user' && isSegments(message.segments, 'operator')) {
    return <>{message.segments.map((seg, i) => <Fragment key={i}>{collapsedStubForSegment(seg)}</Fragment>)}</>
  }
  const decoded = decodeEventRow(message, 'operator')
  const variant = decoded.kind === 'known' ? decoded.event.variant : undefined
  const text = message.text || (decoded.kind === 'known' ? projectEvent(decoded.event, '@system').title : '')
  return <div data-system-run-stub="" data-event-variant={variant}>
    {message.ts && <time>{message.ts}</time>}
    {text}
  </div>
}

function SystemRun<T extends SystemEntry>({ entries, render, renderCollapsed, onToggle, onReveal }: {
  entries: T[]
  render: (entry: T) => ReactNode
  renderCollapsed?: (entry: T) => ReactNode
  onToggle?: () => void
  onReveal?: () => void
}) {
  const [expanded, setExpanded] = useState(false)
  const detailsRef = useRef<HTMLDetailsElement | null>(null)
  const mountedKeys = useRef(new Set<string>())
  const collapsible = entries.length > 1
  const open = !collapsible || expanded
  const collapsibleRef = useRef(collapsible); collapsibleRef.current = collapsible
  const expandedRef = useRef(expanded); expandedRef.current = expanded
  const onRevealRef = useRef(onReveal); onRevealRef.current = onReveal
  if (open) {
    for (const entry of entries) mountedKeys.current.add(entry.key)
  }
  useLayoutEffect(() => {
    const el = detailsRef.current
    if (!el) return
    const expand: RevealHandler = (sync) => {
      if (!collapsibleRef.current || expandedRef.current) return false
      expandedRef.current = true
      if (sync) {
        try { flushSync(() => setExpanded(true)) }
        catch { setExpanded(true) }
      } else {
        setExpanded(true)
      }
      onRevealRef.current?.()
      return true
    }
    systemRunExpanders.set(el, expand)
    const onBeforeMatch = () => {
      expand(true)
      if (!el.open) el.open = true
    }
    el.addEventListener('beforematch', onBeforeMatch)
    return () => {
      systemRunExpanders.delete(el)
      el.removeEventListener('beforematch', onBeforeMatch)
    }
  }, [])
  const kinds = [...new Set(entries.map(e => e.label))].join(' · ')
  // what each folded change notice changed, one per line (USER 2026-10-30 mc5d2672d3cc9)
  const changes = entries.filter(e => e.change).map(e => `${e.label}: ${e.change}`)
  // Keep the wrapper even for one entry: crossing the threshold cannot
  // remount cards, discard a nested fold, or lose a reply anchor.
  // data-follow-row: closed, the run is one row of the desk's follow-bottom feed (desk.tsx FOLLOW_ROWS)
  return <details ref={detailsRef} className={'transcript-system-run' + (entries.some(e => e.restart) ? ' has-restart' : '')}
    data-follow-row={'run:' + (entries[0]?.key ?? '')}
    open={open} onToggle={e => {
      if (e.target !== e.currentTarget) return
      if (collapsible) setExpanded(e.currentTarget.open)
      onToggle?.()
    }}>
    <summary hidden={!collapsible} className="mailrow sysnotice notepile notice"
      aria-label={`${entries.length} system notices: ${kinds}`}>
      <span className="noticekind">{entries.length} system notices</span>{' '}
      <span className="system-run-kinds" title={[kinds, ...changes].join('\n')}>{kinds}</span>
    </summary>
    <div className="system-run-rows">
      {entries.map(entry => {
        const showFull = open || mountedKeys.current.has(entry.key) || !renderCollapsed
        return <Fragment key={entry.key}>{showFull ? render(entry) : renderCollapsed(entry)}</Fragment>
      })}
    </div>
  </details>
}

export function SystemRuns<T extends SystemEntry>({ entries, render, renderCollapsed, onToggle, onReveal }: {
  entries: T[]
  render: (entry: T) => ReactNode
  renderCollapsed?: (entry: T) => ReactNode
  onToggle?: () => void
  onReveal?: () => void
}) {
  return <>{systemRuns(entries).map(run => run[0].system
    ? <SystemRun key={run[0].key} entries={run} render={render} renderCollapsed={renderCollapsed}
        onToggle={onToggle} onReveal={onReveal} />
    : <Fragment key={run[0].key}>{render(run[0])}</Fragment>)}</>
}

export function revealSystemRuns(element: HTMLElement, options?: { sync?: boolean }): boolean {
  const sync = options?.sync ?? true
  let revealed = false
  for (let parent = element.parentElement; parent; parent = parent.parentElement) {
    if (parent.matches('details.transcript-system-run')) {
      const details = parent as HTMLDetailsElement
      const expand = systemRunExpanders.get(details)
      if (expand?.(sync)) revealed = true
      if (!details.open) details.open = true
    }
  }
  return revealed
}
