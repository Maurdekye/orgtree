// canvas/forwardmail.ts — A FORWARDED MAIL, as the renderer reads it (no rendering here).
//
// USER 2026-11-29 14:39:28Z mb59e62f8fe56, rulings 14:57:14Z m350d24bf7543. A forward is one new mail from the
// user that carries copies of messages from the user's own mailbox. The engine builds it (engine domain/forward.rs):
//   • `body` is the whole text an agent reads: a frame, every forwarded line quoted with "> ", then the note;
//   • `forward` is the same content in parts, for the cards drawn here: `{note, items}`;
//   • a forwarded file is one of the mail's own attachments, with `forward: <index of its item>`.
// The window only names what to forward (`ForwardTarget`): it never sends the quoted text.

import { plainMd } from './markdownmath'
import type { MailAttachment, MailEntry } from '../types'

/** One forwarded message: who wrote it, to whom, when, and its whole text. */
export interface MailForwardItem {
  /** the original's id in the user's mailbox (`ask:<id>` for a question): where a click on the card goes */
  id: string
  from: string
  to: string
  at: string
  kind?: string
  text: string
  /** how many of its files came along */
  files?: number
  names?: string[]
  /** files it had that were no longer on disk */
  missing?: string[]
  /** what it is, when it is more than a message: "Question" */
  label?: string
  /** what it is about, as references the reader opens with its own rights: `@ticket:…`, `@doc:…` */
  refs?: string[]
}
export interface MailForward { note: string; items: MailForwardItem[] }

/** What the window asks the engine to forward: identity only. */
export interface ForwardTarget { kind: 'mail' | 'ask'; id: string }

const isItem = (v: unknown): v is MailForwardItem => !!v && typeof v === 'object'
  && typeof (v as MailForwardItem).from === 'string' && typeof (v as MailForwardItem).text === 'string'

/** The forward a mail row carries, or null: an ordinary mail, or a row from an engine that has none. */
export function mailForward(m: Pick<MailEntry, 'forward'> | null | undefined): MailForward | null {
  const f = m?.forward as { note?: unknown; items?: unknown } | undefined
  if (!f || typeof f !== 'object' || !Array.isArray(f.items)) return null
  const items = f.items.filter(isItem)
  return items.length ? { note: typeof f.note === 'string' ? f.note : '', items } : null
}

/** The files of forwarded message `index`, among the mail's own attachments. */
export const forwardedFiles = (m: Pick<MailEntry, 'attachments'>, index: number): MailAttachment[] =>
  (m.attachments ?? []).filter(a => a.forward === index)

/** The mail's own files: what is left when the forwarded ones are in their cards. */
export const ownFiles = (m: Pick<MailEntry, 'attachments' | 'forward'>): MailAttachment[] =>
  mailForward(m) ? (m.attachments ?? []).filter(a => typeof a.forward !== 'number') : m.attachments ?? []

/** How a party of a forwarded message is named in words. */
export const forwardParty = (id: string): string =>
  id === '@user' || id === 'user' ? 'you' : id === '@system' || id === 'system' ? 'Orgtree' : id

/** One line for a list row or a quote: the user's note, else "Forwarded: <first text>" (never the frame). */
export function forwardBrief(m: Pick<MailEntry, 'forward'>): string | null {
  const f = mailForward(m)
  if (!f) return null
  if (f.note.trim()) return f.note
  const first = f.items.find(it => it.text.trim())?.text.trim()
  const n = f.items.length
  // the forwarded words without their formatting: after "Forwarded: " a callout's marker no longer starts a line
  return first ? `Forwarded: ${plainMd(first)}` : n === 1 ? 'Forwarded message' : `${n} forwarded messages`
}

/** What Copy gives for a forward: each message under a "Forwarded from" line, then the note. */
export function forwardCopyText(m: Pick<MailEntry, 'forward'>): string | null {
  const f = mailForward(m)
  if (!f) return null
  const parts = f.items.map(it => {
    const to = it.to && forwardParty(it.to) !== 'you' ? ` to ${forwardParty(it.to)}` : ''
    const refs = it.refs?.length ? `\n${it.refs.join(' ')}` : ''
    return `${it.label ?? 'Forwarded'} from ${forwardParty(it.from)}${to}${it.at ? ` (${it.at})` : ''}:\n${it.text}${refs}`
  })
  return [...parts, ...(f.note.trim() ? [f.note] : [])].join('\n\n')
}

/** What a timeline entry forwards as, or null when it cannot be forwarded: a message the engine has not
 *  stored yet, one taken back, one whose files are still arriving, and a request that asks no question. */
export function forwardTargetOf(
  entry: {
    mail?: (Pick<MailEntry, 'id'> & { retracted?: boolean }) | null
    ask?: { id: string; question?: string; questions?: unknown[]; tabs?: { kind?: string }[] } | null
  },
  opts: { local?: boolean; moving?: boolean } = {},
): ForwardTarget | null {
  if (opts.local || opts.moving) return null
  const a = entry.ask
  if (a) {
    const asks = !!a.question || !!a.questions?.length || !!a.tabs?.some(t => (t.kind ?? 'question') === 'question')
    return asks && a.id ? { kind: 'ask', id: a.id } : null
  }
  const m = entry.mail
  if (!m?.id || m.retracted === true) return null
  return { kind: 'mail', id: m.id }
}

/** The most messages one forward holds (the engine's `MAX_MESSAGES`). */
export const FORWARD_MAX_MESSAGES = 20
