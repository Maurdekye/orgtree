// dm/unsend.ts — "Unsend" for the user's own messages to own agents & projects
// in Orgtree's chats panel (@ticket:orgtree/orgtree-chats-panel-unsend-for-hub-chats-mail-hu;
// USER 2026-12-06 16:48:55Z mee0ddfbe8aa9).
//
// UX symmetry & wording reused from Hubchat 1.7.0 (cb019ed):
//   - src/lib/cancelsend.ts: UNSEND_LABEL, immediate action (no confirmation),
//     success / missing-attachment toast strings, silent-refusal option
//   - src/components/MessageView.tsx: danger item with UndoIcon at the bottom
//     of the message menu after a separator, absent from hover action bar
//   - src/components/Composer.tsx & Conversation.tsx: Ctrl+Z (Cmd+Z on macOS)
//     when the box is empty unsends the newest own message (showing the exact
//     refusal toast if already read/delivered), never reaches past a read/delivered
//     newest own message, and leaves ArrowUp untouched
//   - docs/cancel-send.md: exact refusal wording on closed windows

import type { RetractResult } from '../api'
import type { UrgentAgentMail } from '../canvas/dnd'
import type { ComposerObject } from '../canvas/composerobjects'
import { attachmentOnlyBody } from '../canvas/attachonly'
import { mailForward, ownFiles } from '../canvas/forwardmail'
import { isMailNotice } from '../canvas/shared'
import type { MailRow } from '../canvas/shared'
import { decodeEventRow, record } from '../events/decode'
import type { EventSourceRef } from '../eventReply'
import type { SelectionDraft, SelectionSnapshot, SourceIdentity } from '../replySelection'
import type { MailEntry } from '../types'
import type { DmEntry, DmKind, DmNode } from './model'

export const UNSEND_LABEL = 'Unsend'
export const ALREADY_READ_REFUSAL = "Already read, so it can't be unsent"
/** USER 2026-12-07 19:27:57Z m422e7808991a: suppress refusal notice when already read > 60 s ago. */
export const SILENT_ALREADY_READ_MS = 60_000
/** Small skew tolerance applied only when comparing a read timestamp against the local client clock. */
export const CLOCK_SKEW_TOLERANCE_MS = 5_000

export function parseTimestampMs(value?: string | number | null): number | null {
  if (typeof value === 'number') return Number.isFinite(value) ? value : null
  if (typeof value !== 'string') return null
  const trimmed = value.trim()
  if (!trimmed) return null
  const ms = Date.parse(trimmed)
  return Number.isFinite(ms) ? ms : null
}

/** Whether an `already_read` unsend refusal should stay silent (no toast/notice).
 *  Uses server `now` when provided; otherwise compares against `clientNowMs` with
 *  a small skew tolerance. Unknown/unparseable `readAt` always shows the notice. */
export function isAlreadyReadSilent(
  readAt?: string | number | null,
  serverNow?: string | number | null,
  clientNowMs: number = Date.now(),
): boolean {
  const readMs = parseTimestampMs(readAt)
  if (readMs === null) return false
  const serverMs = parseTimestampMs(serverNow)
  if (serverMs !== null) {
    return serverMs - readMs > SILENT_ALREADY_READ_MS
  }
  return clientNowMs - readMs > SILENT_ALREADY_READ_MS + CLOCK_SKEW_TOLERANCE_MS
}

/** True ONLY when `err` is an `already_read` unsend refusal whose read happened
 *  more than 60 s ago. Every other refusal (already_delivered, foreign, unknown,
 *  decisions, hub/network errors) returns false so its notice keeps showing. */
export function isSilentAlreadyReadRefusal(
  err: unknown,
  fallbackReadAt?: string | null,
  clientNowMs: number = Date.now(),
): boolean {
  const rec = err && typeof err === 'object'
    ? err as { reason?: unknown; read_at?: unknown; now?: unknown }
    : null
  const reason = typeof rec?.reason === 'string' ? rec.reason : undefined
  const isAlreadyRead = reason === 'already_read'
    || (reason === undefined && unsendRefusalText(err) === ALREADY_READ_REFUSAL)
  if (!isAlreadyRead) return false
  const readAt = ((typeof rec?.read_at === 'string' && rec.read_at)
    || (typeof rec?.read_at === 'number' ? rec.read_at : undefined))
    ?? fallbackReadAt
  const serverNow = typeof rec?.now === 'number' || typeof rec?.now === 'string' ? rec.now : undefined
  return isAlreadyReadSilent(readAt, serverNow, clientNowMs)
}

/** True while a context menu, sketch sheet, dialog or other modal overlay is open
 *  above `panel`, so Ctrl/Cmd+Z belongs to that surface rather than unsending. */
export function hasOpenMenuOrDialog(doc: Document, panel: Element | null): boolean {
  if (doc.querySelector('[role="menu"], .ctxmenu, .ctx-menu, .sketch-sheet')) return true
  const dialogs = [...doc.querySelectorAll('[role="dialog"], [aria-modal="true"]')]
  if (dialogs.some(d => d !== panel && (!panel || !d.contains(panel)))) return true
  if (panel) {
    const myOverlay = panel.closest('.overlay')
    const otherOverlays = [...doc.querySelectorAll('.overlay:not(.overlay-pinned):not(.overlay-detached)')]
    if (otherOverlays.some(ov => ov !== myOverlay)) return true
  }
  return false
}

export function unsendToast(missing?: readonly string[]): string {
  return missing && missing.length > 0
    ? `Message unsent — couldn't restore ${missing.join(', ')}`
    : 'Message unsent'
}

export function unsendRefusalText(err: unknown): string {
  const raw = err instanceof Error ? err.message : String(err)
  if (/already delivered \(or is not yours to retract\)/i.test(raw)) {
    return "Already delivered, so it can't be unsent"
  }
  return raw || "Couldn't unsend message"
}

export interface UnsendTarget {
  nid: string
  mid: string
}

/** Whether outgoing chat entry `e` can be unsent from Orgtree's chats panel.
 *  - Own-agent pending mail (`delivered === false`, not delivering, not retracted)
 *  - Waiting project queue jobs (`e.job.state === 'waiting'` and `delivered === false`)
 *  - Pure-question ask answers (`answer.ask`, or `answer.batch` with only ask/skipped sections)
 *  - Excludes megaphone sends, credit/scope/permission decisions, held/done/dead project jobs,
 *    and anything outside this org's live/known nodes (never calls a hub). */
export function canUnsendEntry(
  e: DmEntry,
  m: MailRow,
  chatKind: DmKind,
  peer: string,
  nodes: ReadonlyMap<string, DmNode>,
): UnsendTarget | null {
  if (!e.out || e.megaphone || !m.id) return null
  const mail = m as MailEntry
  if (mail.retracted === true || mail.delivering === true) return null
  if (e.job) {
    if (e.job.state !== 'waiting' || mail.delivered !== false) return null
  } else if (mail.delivered !== false) {
    return null
  }
  const recipient = e.via ?? (chatKind === 'agent' || chatKind === 'project' ? peer : (m as { to?: string }).to ?? '')
  const target = nodes.get(recipient)
  if (!target) return null
  if (target.kind === 'project' && (!e.job || e.job.state !== 'waiting')) return null

  const decoded = decodeEventRow(m, 'operator')
  if (decoded.kind === 'known') {
    const v = decoded.event.variant
    if (v.startsWith('decision.')) return null
    if (v === 'answer.batch') {
      const sections = decoded.event.sections
      if (!sections.length || !sections.every(s => s.kind === 'ask' || s.kind === 'skipped')) return null
    }
  }
  return { nid: target.id, mid: m.id }
}

export interface EntryUnsendRefusal {
  text: string
  silent: boolean
}

/** Exact refusal notice (and silence verdict) when Ctrl/Cmd+Z lands on a newest
 *  outgoing entry that cannot be unsent (matches `http/nodes.rs::retract`). */
export function unsendRefusalOutcomeForEntry(
  e: DmEntry,
  m: MailRow,
  chatKind: DmKind,
  peer: string,
  nodes: ReadonlyMap<string, DmNode>,
  clientNowMs: number = Date.now(),
): EntryUnsendRefusal | null {
  if (!e.out || !m.id) return null
  if (e.megaphone) return { text: "Broadcast messages can't be unsent", silent: false }
  const mail = m as MailEntry
  if (mail.retracted === true) return { text: 'Already unsent', silent: false }
  const decoded = decodeEventRow(m, 'operator')
  if (decoded.kind === 'known') {
    const v = decoded.event.variant
    if (v.startsWith('decision.')) return { text: "Credit, scope and permission decisions can't be unsent", silent: false }
    if (v === 'answer.batch') {
      const sections = decoded.event.sections
      if (!sections.length || !sections.every(s => s.kind === 'ask' || s.kind === 'skipped')) {
        return { text: "Credit, scope and permission decisions can't be unsent", silent: false }
      }
    }
  }
  if (mail.delivering === true) return { text: "Already delivered, so it can't be unsent", silent: false }
  const recipient = e.via ?? (chatKind === 'agent' || chatKind === 'project' ? peer : (m as { to?: string }).to ?? '')
  const target = nodes.get(recipient)
  if (e.job) {
    if (e.job.state !== 'waiting' || mail.delivered !== false) return { text: "Already delivered, so it can't be unsent", silent: false }
  } else if (mail.delivered !== false) {
    if (target?.kind === 'project') {
      return { text: "Already delivered, so it can't be unsent", silent: false }
    }
    return {
      text: ALREADY_READ_REFUSAL,
      silent: isAlreadyReadSilent(mail.read_at, undefined, clientNowMs),
    }
  }
  if (!target) return { text: "That message isn't yours to unsend, or no longer exists", silent: false }
  if (target.kind === 'project' && (!e.job || e.job.state !== 'waiting')) {
    return { text: "Already delivered, so it can't be unsent", silent: false }
  }
  return { text: "Already delivered, so it can't be unsent", silent: false }
}

/** Exact refusal text when Ctrl/Cmd+Z lands on a newest outgoing entry that
 *  cannot be unsent (matches `http/nodes.rs::retract`). */
export function unsendRefusalForEntry(
  e: DmEntry,
  m: MailRow,
  chatKind: DmKind,
  peer: string,
  nodes: ReadonlyMap<string, DmNode>,
): string | null {
  return unsendRefusalOutcomeForEntry(e, m, chatKind, peer, nodes)?.text ?? null
}

/** If resolved pure-question ask `askId` has an unsendable outgoing answer mail
 *  in `entries`, return that entry so right-clicking the resolved ask card can
 *  unsend it too. */
export function findUnsendableAskAnswer(
  askId: string,
  answerMailId: string | undefined,
  entries: readonly DmEntry[],
  chatKind: DmKind,
  peer: string,
  nodes: ReadonlyMap<string, DmNode>,
): DmEntry | null {
  for (let i = entries.length - 1; i >= 0; i--) {
    const e = entries[i]!
    if (!e.out || !e.mail) continue
    const matchesMail = Boolean(answerMailId && e.mail.id === answerMailId)
    let matchesAsk = false
    if (!matchesMail) {
      const decoded = decodeEventRow(e.mail, 'operator')
      if (decoded.kind === 'known' && (decoded.event.variant === 'answer.batch' || decoded.event.variant === 'answer.ask')) {
        const obj = decoded.event.object as { id?: string } | undefined
        if (obj?.id && String(obj.id) === String(askId)) matchesAsk = true
      }
    }
    if ((matchesMail || matchesAsk) && canUnsendEntry(e, e.mail, chatKind, peer, nodes)) {
      return e
    }
  }
  return null
}

export interface RestoredComposerState {
  text: string
  attached: { name: string; path: string; bytes: number }[]
  replyIds: string[]
  object: ComposerObject | null
  selections: SelectionDraft[]
  notice: boolean
  urgent?: UrgentAgentMail
}

function stripReplyPrefix(kind: 'work_item' | 'document', gist: string): string {
  return kind === 'work_item'
    ? gist.replace(/^docket item [^:]+:\s*/i, '').trim()
    : gist.replace(/^document:\s*/i, '').trim()
}

/** Reconstruct the exact composer state from an unsent outgoing `MailRow` plus
 *  the engine's `RetractResult` (untruncated body + missing attachment list). */
export function extractUnsentComposerState(
  m: MailRow,
  slug: string,
  res?: RetractResult,
): RestoredComposerState {
  const decoded = decodeEventRow(m, 'operator')
  const forward = mailForward(m)
  const rawBody = res?.body != null ? res.body : (m.body ?? '')
  let text = ''
  if (forward) {
    text = forward.note
  } else if (decoded.kind === 'known' && decoded.event.variant === 'reply.docket' && rawBody.startsWith('[DOCKET REPLY')) {
    text = decoded.event.body ?? ''
  } else if (!attachmentOnlyBody(rawBody, m.attachments)) {
    text = rawBody
  }

  const missingPaths = new Set(res?.missing_paths ?? [])
  const missingNames = new Set(res?.missing_attachments ?? [])
  const attached: { name: string; path: string; bytes: number }[] = []
  for (const a of ownFiles(m)) {
    if ((a as { transfer_removed?: boolean }).transfer_removed === true) continue
    const path = typeof a.path === 'string' ? a.path : ''
    if (!path) continue
    if (missingPaths.has(path)) continue
    if (missingPaths.size === 0 && missingNames.size > 0 && a.name && missingNames.has(a.name)) continue
    attached.push({
      name: a.name ?? path.split(/[\\/]/).pop() ?? path,
      path,
      bytes: typeof a.bytes === 'number' ? a.bytes : 0,
    })
  }

  const replyIds: string[] = []
  let object: ComposerObject | null = null
  const selections: SelectionDraft[] = []
  const rawReplies: readonly unknown[] = m.replies?.length ? m.replies : m.reply_to ? [m.reply_to] : []
  for (const rawItem of rawReplies) {
    if (!record(rawItem)) continue
    const item: Record<string, unknown> = rawItem
    const id = typeof item.id === 'string' ? item.id : typeof item.slug === 'string' ? item.slug : ''
    const kind = typeof item.kind === 'string' ? item.kind : ''
    const targetOrg = typeof item.org === 'string' && item.org ? item.org : slug
    const rawSel = item.selection
    if (record(rawSel) && rawSel.version === 1 && typeof rawSel.excerpt === 'string' && record(rawSel.selector)) {
      const snapshot = rawSel as unknown as SelectionSnapshot
      let target: SourceIdentity | null = null
      if (kind === 'work_item' && id) target = { kind: 'work_item', org: targetOrg, slug: id }
      else if (kind === 'document' && id) target = { kind: 'document', org: targetOrg, id }
      else if (record(item.source_event_ref)) {
        target = { source_event_ref: item.source_event_ref as unknown as EventSourceRef, ...(id ? { mail_id: id } : {}) }
      } else if (id) target = { kind: 'mail', org: targetOrg, id }
      if (target) selections.push({ target, selection: snapshot.selector, snapshot,
        ...(kind === 'mail' && typeof item.from === 'string' && item.from ? { sender: item.from } : {}) })
      continue
    }
    if ((kind === 'work_item' || kind === 'document') && id) {
      if (!object) {
        const title = (typeof item.title === 'string' && item.title)
          || (typeof item.gist === 'string' && stripReplyPrefix(kind, item.gist))
          || id
        object = {
          kind,
          org: targetOrg,
          id,
          title,
          ...(typeof item.from === 'string' && item.from ? { sender: item.from } : {}),
        }
      }
      continue
    }
    if ((!kind || kind === 'mail') && id && !replyIds.includes(id)) {
      replyIds.push(id)
    }
  }

  if (!rawReplies.length && decoded.kind === 'known') {
    const ev = decoded.event
    if (ev.variant === 'reply.docket' && ev.object && !object) {
      object = { kind: 'work_item', org: ev.object.org || slug, id: ev.object.slug, title: ev.object.title || ev.object.slug }
    } else if (ev.variant === 'reply.document' && ev.object && !object) {
      object = { kind: 'document', org: ev.object.org || slug, id: ev.object.id, title: ev.object.title || ev.object.id }
    } else if (ev.variant === 'reply.mail' && ev.object?.id && !replyIds.includes(ev.object.id)) {
      replyIds.push(ev.object.id)
    }
  }

  const notice = isMailNotice(m)
  const urgent: UrgentAgentMail | undefined = m.urgent
    ? { urgent: true, ...(m.urgent_reason ? { urgent_reason: m.urgent_reason } : {}) }
    : undefined

  return { text, attached, replyIds, object, selections, notice, urgent }
}
