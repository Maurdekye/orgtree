// canvas/reactions.tsx — shared message reaction bar, popover picker & optimistic mutation hook (4.10.0).
// Mirrors Hubchat 1.7.0 reaction UX on Orgtree's own popout-safe portal & token system.

import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import type { CSSProperties, KeyboardEvent as ReactKeyboardEvent, MouseEvent as ReactMouseEvent } from 'react'
import { createPortal } from 'react-dom'
import { reactToMail } from '../api'
import { AddIcon, AddReactionIcon } from '../icons'
import { useEsc } from './shared'
import { EmojiPicker } from './EmojiPicker'
import { canonicalizeSingleEmoji } from './emojiData'
import { recordRecentEmoji, type AnchorRect } from './emojiPickerState'
import type { MailReaction, ToastFn } from '../types'
import type { MailRow } from './shared'
import type { MenuReactionStrip } from './contextmenu'
import './reactions.css'

export { EmojiPicker } from './EmojiPicker'
export {
  clampFullPickerRect,
  loadRecentEmojis,
  loadSkinTone,
  recordRecentEmoji,
  saveSkinTone,
  searchEmojis,
  type AnchorRect,
} from './emojiPickerState'

/** Curated 7-emoji quick strip matching Hubchat 1.7.0 (Q2-A). */
export const QUICK_REACTION_EMOJIS = ['👍', '❤️', '😂', '😮', '😢', '👀', '✅'] as const

const TITLEBAR_FLOOR = 36
const EDGE_GAP = 8

/** Canonicalize emoji to match engine `domain/reactions/emoji.rs` 1:1 (text-default keeps FE0F;
 *  emoji-presentation and toned elements drop FE0F; keycaps insert FE0F; ZWJ elements canonicalized). */
export function canonicalReactionEmoji(raw: string): string {
  const s = raw.trim()
  if (!s) return ''
  return canonicalizeSingleEmoji(s) ?? s.replace(/\uFE0E/g, '')
}

/** Display form (guarantees color emoji presentation for bare heart). */
export function displayReactionEmoji(raw: string): string {
  const c = canonicalReactionEmoji(raw)
  return c === '❤' ? '❤️' : c
}

export interface ReactionGroup {
  emoji: string
  display: string
  count: number
  mine: boolean
  actors: readonly { by: string; actor_kind: string; actor_id: string; at: string }[]
  tooltip: string
}

function actorLabel(r: MailReaction): string {
  if (r.actor_kind === 'user' || r.actor_id === '@user') return 'You'
  return r.by || r.actor_id
}

/** Group flat wire reactions by canonical emoji in first-seen order with full local + external attribution tooltips. */
export function groupReactions(
  reactions?: readonly MailReaction[],
  ownActorKind = 'user',
  ownActorId = '@user',
): ReactionGroup[] {
  if (!reactions?.length) return []
  const byEmoji = new Map<string, {
    emoji: string
    display: string
    mine: boolean
    actors: { by: string; actor_kind: string; actor_id: string; at: string }[]
  }>()
  for (const r of reactions) {
    const emoji = canonicalReactionEmoji(r.emoji)
    if (!emoji) continue
    const isMine = r.actor_kind === ownActorKind && r.actor_id === ownActorId
    let g = byEmoji.get(emoji)
    if (!g) {
      g = { emoji, display: displayReactionEmoji(emoji), mine: false, actors: [] }
      byEmoji.set(emoji, g)
    }
    if (isMine) g.mine = true
    const dup = g.actors.some(a => a.actor_kind === r.actor_kind && a.actor_id === r.actor_id)
    if (!dup) {
      g.actors.push({ by: actorLabel(r), actor_kind: r.actor_kind, actor_id: r.actor_id, at: r.at })
    }
  }
  return [...byEmoji.values()].map(g => ({
    emoji: g.emoji,
    display: g.display,
    count: g.actors.length,
    mine: g.mine,
    actors: g.actors,
    tooltip: `${g.display} ${g.actors.map(a => a.by).join(', ')}`,
  }))
}

/** Whether the desktop user may add/remove reactions on this mail row (plan.md §6.2 & Q5-A). */
export function canUserReactToMail(
  m: MailRow,
  opts?: { local?: boolean; system?: boolean; readonly?: boolean },
): boolean {
  if (opts?.readonly || opts?.local || opts?.system) return false
  if (!m.id || m._ask || m.retracted) return false
  if (m.kind === 'reaction') return false
  if (m.from === '@system' || m.from === 'system') return false
  return true
}

/** Build the compact 7-emoji quick-reaction strip entry (plus optional "+" button) for ContextMenu. */
export function quickReactionStrip(
  reactions: readonly MailReaction[] | undefined,
  onPick: (emoji: string, active: boolean) => void,
  onMore?: (rect: AnchorRect, doc: Document) => void,
): MenuReactionStrip {
  const mine = new Set(
    groupReactions(reactions)
      .filter(g => g.mine)
      .map(g => g.emoji),
  )
  return {
    kind: 'reactions',
    emojis: QUICK_REACTION_EMOJIS.map(e => {
      const canon = canonicalReactionEmoji(e)
      return { emoji: canon, display: displayReactionEmoji(canon), active: mine.has(canon) }
    }),
    onPick,
    ...(onMore ? { onMore } : {}),
  }
}

/** Apply an optimistic add/remove for the local user on a reactions array. */
function optimisticMutate(
  current: readonly MailReaction[] | undefined,
  rawEmoji: string,
  op: 'add' | 'remove',
): MailReaction[] {
  const canon = canonicalReactionEmoji(rawEmoji)
  const list = [...(current ?? [])]
  if (op === 'remove') {
    return list.filter(r => !(r.actor_kind === 'user' && r.actor_id === '@user' && canonicalReactionEmoji(r.emoji) === canon))
  }
  const has = list.some(r => r.actor_kind === 'user' && r.actor_id === '@user' && canonicalReactionEmoji(r.emoji) === canon)
  if (has) return list
  list.push({ emoji: canon, by: 'user', actor_kind: 'user', actor_id: '@user', at: new Date().toISOString() })
  return list
}

function reactionsKey(list: readonly MailReaction[] | undefined): string {
  if (!list?.length) return ''
  return list
    .map(r => `${r.actor_kind}:${r.actor_id}:${canonicalReactionEmoji(r.emoji)}`)
    .sort()
    .join('|')
}

/** Shared optimistic reaction mutation hook for DmPanel, Classic Inbox, and AttentionQueue. */
export function useMailReactions(slug: string, toast?: ToastFn, onChanged?: () => void) {
  const [overrides, setOverrides] = useState<Map<string, { reactions: MailReaction[]; key: string }>>(() => new Map())
  const [fullPicker, setFullPicker] = useState<{ mail: { id?: string; reactions?: MailReaction[] }; rect: AnchorRect; doc: Document } | null>(null)
  const inflight = useRef<Set<string>>(new Set())

  const reactionsOf = useCallback((m: { id?: string; reactions?: MailReaction[] }): readonly MailReaction[] | undefined => {
    if (!m.id) return m.reactions
    const ov = overrides.get(m.id)
    if (!ov) return m.reactions
    // Once server SSE/prop catches up to the authoritative key, use the server array directly.
    if (reactionsKey(m.reactions) === ov.key) return m.reactions
    return ov.reactions
  }, [overrides])

  const toggle = useCallback((
    m: { id?: string; reactions?: MailReaction[] },
    rawEmoji: string,
    currentlyMine: boolean,
  ) => {
    if (!m.id || !slug) return
    const mid = m.id
    const canon = canonicalReactionEmoji(rawEmoji)
    if (!canon) return
    const lockKey = `${mid}:${canon}`
    if (inflight.current.has(lockKey)) return
    inflight.current.add(lockKey)

    const op: 'add' | 'remove' = currentlyMine ? 'remove' : 'add'
    if (op === 'add') recordRecentEmoji(canon)
    const base = reactionsOf(m)
    const optimistic = optimisticMutate(base, canon, op)
    setOverrides(prev => {
      const next = new Map(prev)
      next.set(mid, { reactions: optimistic, key: reactionsKey(optimistic) })
      return next
    })

    void reactToMail(slug, mid, canon, op)
      .then(res => {
        const authoritative = Array.isArray(res.reactions) ? res.reactions : optimistic
        setOverrides(prev => {
          const next = new Map(prev)
          next.set(mid, { reactions: authoritative, key: reactionsKey(authoritative) })
          return next
        })
        onChanged?.()
      })
      .catch((e: Error) => {
        setOverrides(prev => {
          const next = new Map(prev)
          next.delete(mid)
          return next
        })
        toast?.([`could not react: ${e.message}`])
      })
      .finally(() => {
        inflight.current.delete(lockKey)
      })
  }, [slug, reactionsOf, toast, onChanged])

  const openFullPicker = useCallback((mail: { id?: string; reactions?: MailReaction[] }, rect: AnchorRect, doc: Document) => {
    setFullPicker({ mail, rect, doc })
  }, [])

  const pickerNode = fullPicker ? (
    <EmojiPicker
      anchorRect={fullPicker.rect}
      doc={fullPicker.doc}
      reactions={reactionsOf(fullPicker.mail)}
      onPick={(emoji, mine) => {
        setFullPicker(null)
        toggle(fullPicker.mail, emoji, mine)
      }}
      onClose={() => setFullPicker(null)}
    />
  ) : null

  return { reactionsOf, toggle, openFullPicker, pickerNode }
}

/** Pill bar rendering grouped reactions + optional interactive [+] add button. */
export function ReactionBar({
  reactions,
  align = 'start',
  compact = false,
  readonly = false,
  showAdd = false,
  onToggle,
  onAddClick,
  busyEmoji,
}: {
  reactions?: readonly MailReaction[]
  align?: 'start' | 'end'
  compact?: boolean
  readonly?: boolean
  showAdd?: boolean
  onToggle?: (emoji: string, currentlyMine: boolean) => void
  onAddClick?: (anchor: HTMLElement) => void
  busyEmoji?: string | null
}) {
  const groups = useMemo(() => groupReactions(reactions), [reactions])
  const canAdd = !readonly && showAdd && Boolean(onAddClick)
  if (!groups.length && !canAdd) return null

  const stop = (e: ReactMouseEvent) => e.stopPropagation()

  return (
    <div
      className={'reacts' + (align === 'end' ? ' reacts-end' : '') + (compact ? ' reacts-compact' : '')}
      role="group"
      aria-label="Message reactions"
    >
      {groups.map(g => {
        const showCount = g.count >= 2
        if (readonly || !onToggle) {
          return (
            <span
              key={g.emoji}
              className={'react-pill readonly' + (g.mine ? ' mine' : '')}
              title={g.tooltip}
              aria-label={g.tooltip}
            >
              <span className="react-emoji" aria-hidden="true">{g.display}</span>
              {showCount && <span className="react-count">{g.count}</span>}
            </span>
          )
        }
        const busy = busyEmoji === g.emoji
        return (
          <button
            key={g.emoji}
            type="button"
            className={'react-pill' + (g.mine ? ' mine' : '')}
            title={g.mine ? `${g.tooltip} — click to remove` : `${g.tooltip} — click to add`}
            aria-label={g.tooltip}
            aria-pressed={g.mine}
            disabled={busy}
            onClick={e => { stop(e); onToggle(g.emoji, g.mine) }}
          >
            <span className="react-emoji" aria-hidden="true">{g.display}</span>
            {showCount && <span className="react-count">{g.count}</span>}
          </button>
        )
      })}
      {canAdd && (
        <button
          type="button"
          className="react-add"
          title="Add reaction"
          aria-label="Add reaction"
          aria-haspopup="menu"
          onClick={e => { stop(e); onAddClick?.(e.currentTarget) }}
        >
          <AddReactionIcon fontSize="inherit" />
        </button>
      )}
    </div>
  )
}

/** Popout-safe emoji reaction popover clamped below the 32px titlebar.
 *  Closes on outside pointerdown, Escape, ancestor scroll, wheel, resize, blur — NEVER on mouseLeave. */
export function ReactionPicker({
  anchor,
  reactions,
  onPick,
  onClose,
}: {
  anchor: HTMLElement | null
  reactions?: readonly MailReaction[]
  onPick: (emoji: string, currentlyMine: boolean) => void
  onClose: () => void
}) {
  const ref = useRef<HTMLDivElement>(null)
  const [pos, setPos] = useState<{ left: number; top: number }>({ left: EDGE_GAP, top: TITLEBAR_FLOOR })
  const [expanded, setExpanded] = useState<{ rect: AnchorRect; doc: Document } | null>(null)
  const doc = anchor?.ownerDocument ?? null

  useEffect(() => {
    if (!anchor) setExpanded(null)
  }, [anchor])

  useEsc(onClose, Boolean(anchor && doc && !expanded), doc ?? undefined)

  useLayoutEffect(() => {
    if (!anchor || !ref.current || expanded) return
    const el = ref.current
    const win = anchor.ownerDocument.defaultView ?? window
    const ar = anchor.getBoundingClientRect()
    const pw = el.offsetWidth || 272
    const ph = el.offsetHeight || 40
    const vw = win.innerWidth || 1024
    const vh = win.innerHeight || 768

    let top = ar.top - ph - 6
    if (top < TITLEBAR_FLOOR) top = ar.bottom + 6
    top = Math.max(TITLEBAR_FLOOR, Math.min(top, vh - ph - EDGE_GAP))

    let left = ar.left + ar.width / 2 - pw / 2
    left = Math.max(EDGE_GAP, Math.min(left, vw - pw - EDGE_GAP))

    setPos({ left, top })
    el.querySelector<HTMLButtonElement>('button.react-pick-btn')?.focus({ preventScroll: true })
  }, [anchor, expanded])

  useEffect(() => {
    if (!anchor || !doc || expanded) return
    const win = doc.defaultView ?? window
    const outside = (e: Event) => {
      const t = e.target as Node | null
      if (t && (ref.current?.contains(t) || anchor.contains(t))) return
      onClose()
    }
    const scrolled = (e: Event) => {
      const t = e.target as Node | null
      if (t && ref.current?.contains(t)) return
      const target = t as Element | null
      if (anchor.isConnected && target && typeof target.contains === 'function' && !target.contains(anchor)) return
      onClose()
    }
    const away = () => onClose()
    doc.addEventListener('pointerdown', outside, true)
    doc.addEventListener('contextmenu', outside, true)
    doc.addEventListener('wheel', outside, true)
    doc.addEventListener('scroll', scrolled, true)
    win.addEventListener('resize', away)
    win.addEventListener('blur', away)
    return () => {
      doc.removeEventListener('pointerdown', outside, true)
      doc.removeEventListener('contextmenu', outside, true)
      doc.removeEventListener('wheel', outside, true)
      doc.removeEventListener('scroll', scrolled, true)
      win.removeEventListener('resize', away)
      win.removeEventListener('blur', away)
    }
  }, [anchor, doc, expanded, onClose])

  const mine = useMemo(
    () => new Set(groupReactions(reactions).filter(g => g.mine).map(g => g.emoji)),
    [reactions],
  )

  if (!anchor || !doc?.body) return null

  if (expanded) {
    return (
      <EmojiPicker
        anchor={anchor}
        anchorRect={expanded.rect}
        doc={expanded.doc}
        reactions={reactions}
        onPick={(em, active) => { setExpanded(null); onPick(em, active) }}
        onClose={() => { setExpanded(null); onClose() }}
      />
    )
  }

  const onKeyDown = (e: ReactKeyboardEvent<HTMLDivElement>) => {
    e.stopPropagation()
    const btns = Array.from(ref.current?.querySelectorAll<HTMLButtonElement>('button.react-pick-btn, button.react-pick-more') ?? [])
    if (!btns.length) return
    const idx = btns.indexOf(doc.activeElement as HTMLButtonElement)
    let next: number | null = null
    if (e.key === 'ArrowRight' || e.key === 'ArrowDown') next = idx < 0 ? 0 : (idx + 1) % btns.length
    else if (e.key === 'ArrowLeft' || e.key === 'ArrowUp') next = idx < 0 ? btns.length - 1 : (idx - 1 + btns.length) % btns.length
    else if (e.key === 'Home') next = 0
    else if (e.key === 'End') next = btns.length - 1
    else if (e.key === 'Tab') { e.preventDefault(); onClose(); return }
    if (next !== null) { e.preventDefault(); btns[next]!.focus() }
  }

  const stop = (e: { stopPropagation: () => void }) => e.stopPropagation()
  const style: CSSProperties = { left: pos.left, top: pos.top }

  return createPortal(
    <div
      ref={ref}
      className="react-picker"
      role="menu"
      aria-label="Pick a reaction"
      style={style}
      onKeyDown={onKeyDown}
      onPointerDown={stop}
      onMouseDown={stop}
      onClick={stop}
      onContextMenu={e => { e.preventDefault(); e.stopPropagation() }}
    >
      {QUICK_REACTION_EMOJIS.map(em => {
        const canon = canonicalReactionEmoji(em)
        const active = mine.has(canon)
        return (
          <button
            key={canon}
            type="button"
            role="menuitem"
            className={'react-pick-btn' + (active ? ' mine' : '')}
            aria-label={active ? `Remove ${em} reaction` : `React with ${em}`}
            aria-pressed={active}
            title={active ? `Remove ${em}` : `React with ${em}`}
            onClick={() => { onPick(canon, active); onClose() }}
          >
            {displayReactionEmoji(canon)}
          </button>
        )
      })}
      <button
        type="button"
        role="menuitem"
        className="react-pick-more"
        aria-label="More reactions"
        title="More reactions"
        onClick={() => {
          const r = anchor.getBoundingClientRect()
          setExpanded({ rect: { left: r.left, right: r.right, top: r.top, bottom: r.bottom }, doc })
        }}
      >
        <AddIcon fontSize="inherit" />
      </button>
    </div>,
    doc.body,
  )
}
