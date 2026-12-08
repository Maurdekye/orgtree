// canvas/EmojiPicker.tsx — shared searchable full emoji picker for Orgtree desktop.
// Popout-safe (portals into originating Document.body, clamped below 32px titlebar)
// and symmetrical in layout and interaction with Hubchat's EmojiPicker.
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import type { CSSProperties, KeyboardEvent as ReactKeyboardEvent } from 'react'
import { createPortal } from 'react-dom'
import {
  ActivityIcon,
  CloseIcon,
  FlagIcon,
  FoodIcon,
  LightbulbIcon,
  MoodIcon,
  PawIcon,
  PersonIcon,
  ScheduleIcon,
  SearchIcon,
  TagIcon,
  TravelIcon,
} from '../icons'
import type { MailReaction } from '../types'
import { useEsc } from './shared'
import {
  applySkinTone,
  describeEmoji,
  EMOJI_CATEGORIES,
  getEmojiByChar,
  getEmojiEntries,
  SKIN_TONES,
  type EmojiCategoryId,
} from './emojiData'
import {
  clampFullPickerRect,
  loadRecentEmojis,
  loadSkinTone,
  saveSkinTone,
  searchEmojis,
  type AnchorRect,
} from './emojiPickerState'
import { canonicalReactionEmoji, groupReactions } from './reactions'

type TabId = 'recent' | EmojiCategoryId

interface SectionData {
  id: TabId | 'search'
  label: string
  items: { emoji: string; name: string; key: string }[]
}

function TabIcon({ id }: { id: TabId }) {
  switch (id) {
    case 'recent': return <ScheduleIcon fontSize="inherit" />
    case 'smileys': return <MoodIcon fontSize="inherit" />
    case 'people': return <PersonIcon fontSize="inherit" />
    case 'animals': return <PawIcon fontSize="inherit" />
    case 'food': return <FoodIcon fontSize="inherit" />
    case 'travel': return <TravelIcon fontSize="inherit" />
    case 'activities': return <ActivityIcon fontSize="inherit" />
    case 'objects': return <LightbulbIcon fontSize="inherit" />
    case 'symbols': return <TagIcon fontSize="inherit" />
    case 'flags': return <FlagIcon fontSize="inherit" />
  }
}

export function EmojiPicker({
  anchor,
  anchorRect,
  doc,
  reactions,
  onPick,
  onClose,
}: {
  anchor?: HTMLElement | null
  anchorRect: AnchorRect | null
  doc: Document | null
  reactions?: readonly MailReaction[]
  onPick: (emoji: string, currentlyMine: boolean) => void
  onClose: () => void
}) {
  const ref = useRef<HTMLDivElement>(null)
  const searchRef = useRef<HTMLInputElement>(null)
  const bodyRef = useRef<HTMLDivElement>(null)
  const sectionRefs = useRef<Record<string, HTMLElement | null>>({})

  const [query, setQuery] = useState('')
  const [tone, setTone] = useState<number>(() => loadSkinTone())
  const [recents] = useState<string[]>(() => loadRecentEmojis())
  const [activeTab, setActiveTab] = useState<TabId>(() => (loadRecentEmojis().length > 0 ? 'recent' : 'smileys'))
  const [preview, setPreview] = useState<{ emoji: string; name: string } | null>(null)
  const [pos, setPos] = useState<{ left: number; top: number } | null>(null)

  const open = Boolean(anchorRect && doc?.body)
  useEsc(onClose, open, doc ?? undefined)

  const entries = useMemo(() => getEmojiEntries(), [])
  const byChar = useMemo(() => getEmojiByChar(), [])

  const mine = useMemo(
    () => new Set(groupReactions(reactions).filter(g => g.mine).map(g => g.emoji)),
    [reactions],
  )

  const sections = useMemo<SectionData[]>(() => {
    const trimmed = query.trim()
    if (trimmed) {
      const hits = searchEmojis(trimmed, entries, tone)
      return [
        {
          id: 'search',
          label: 'Search results',
          items: hits.map(e => {
            const em = e.literal ? e.emoji : applySkinTone(e, tone)
            return { emoji: em, name: e.name, key: (e.literal ? 'l:' : 's:') + em }
          }),
        },
      ]
    }
    const out: SectionData[] = []
    if (recents.length > 0) {
      out.push({
        id: 'recent',
        label: 'Recently used',
        items: recents.map(em => ({
          emoji: em,
          name: describeEmoji(em, byChar),
          key: 'r:' + em,
        })),
      })
    }
    const grouped = new Map<EmojiCategoryId, SectionData['items']>()
    for (const c of EMOJI_CATEGORIES) grouped.set(c.id, [])
    for (const e of entries) {
      const em = applySkinTone(e, tone)
      grouped.get(e.category)!.push({ emoji: em, name: e.name, key: e.category + ':' + e.emoji })
    }
    for (const c of EMOJI_CATEGORIES) {
      out.push({ id: c.id, label: c.label, items: grouped.get(c.id)! })
    }
    return out
  }, [query, entries, byChar, recents, tone])

  const tabs = useMemo<{ id: TabId; label: string }[]>(() => {
    const list: { id: TabId; label: string }[] = []
    if (recents.length > 0) list.push({ id: 'recent', label: 'Recently used' })
    for (const c of EMOJI_CATEGORIES) list.push({ id: c.id, label: c.label })
    return list
  }, [recents.length])

  const visible = open && pos !== null

  useLayoutEffect(() => {
    if (!visible) return
    searchRef.current?.focus({ preventScroll: true })
  }, [visible])

  useLayoutEffect(() => {
    if (!anchorRect || !doc || !ref.current) {
      setPos(null)
      return
    }
    const el = ref.current
    const win = doc.defaultView ?? window
    const pr = el.getBoundingClientRect()
    const w = pr.width || el.offsetWidth || 348
    const h = pr.height || el.offsetHeight || 408
    const vw = win.innerWidth || 1024
    const vh = win.innerHeight || 768
    setPos(clampFullPickerRect(anchorRect, { width: w, height: h }, { width: vw, height: vh }, 36))
  }, [anchorRect, doc])

  useEffect(() => {
    if (!open || !doc) return
    const win = doc.defaultView ?? window
    const outside = (e: Event) => {
      const t = e.target as Node | null
      if (t && (ref.current?.contains(t) || anchor?.contains(t))) return
      onClose()
    }
    const away = () => onClose()
    doc.addEventListener('pointerdown', outside, true)
    doc.addEventListener('contextmenu', outside, true)
    win.addEventListener('resize', away)
    win.addEventListener('blur', away)
    return () => {
      doc.removeEventListener('pointerdown', outside, true)
      doc.removeEventListener('contextmenu', outside, true)
      win.removeEventListener('resize', away)
      win.removeEventListener('blur', away)
    }
  }, [open, doc, anchor, onClose])

  if (!open || !doc?.body) return null

  const choose = (emoji: string) => {
    const canon = canonicalReactionEmoji(emoji)
    onPick(canon, mine.has(canon))
    onClose()
  }

  const chooseTone = (id: number) => {
    setTone(saveSkinTone(id))
  }

  const jumpToTab = (id: TabId) => {
    setActiveTab(id)
    const sec = sectionRefs.current[id]
    const body = bodyRef.current
    if (sec && body) {
      if (typeof sec.scrollIntoView === 'function') sec.scrollIntoView({ block: 'start' })
      else body.scrollTop = sec.offsetTop
    }
  }

  const onBodyScroll = () => {
    if (query.trim()) return
    const body = bodyRef.current
    if (!body) return
    const top = body.scrollTop + 28
    let current: TabId = tabs[0]?.id ?? 'smileys'
    for (const t of tabs) {
      const sec = sectionRefs.current[t.id]
      if (sec && sec.offsetTop <= top) current = t.id
    }
    if (current !== activeTab) setActiveTab(current)
  }

  const onSearchKeyDown = (e: ReactKeyboardEvent<HTMLInputElement>) => {
    if (e.key === 'Enter') {
      const first = sections[0]?.items[0]
      if (query.trim() && first) {
        e.preventDefault()
        e.stopPropagation()
        choose(first.emoji)
      }
    } else if (e.key === 'ArrowDown') {
      const firstBtn = bodyRef.current?.querySelector<HTMLButtonElement>('button.ep-cell')
      if (firstBtn) {
        e.preventDefault()
        e.stopPropagation()
        firstBtn.focus()
      }
    }
  }

  const onGridKeyDown = (e: ReactKeyboardEvent<HTMLDivElement>) => {
    const target = e.target as HTMLElement | null
    if (!target || !target.classList.contains('ep-cell')) return
    const btns = Array.from(bodyRef.current?.querySelectorAll<HTMLButtonElement>('button.ep-cell') ?? [])
    const idx = btns.indexOf(target as HTMLButtonElement)
    if (idx < 0) return

    const cols = 8
    let next: number | null = null
    if (e.key === 'ArrowRight') next = Math.min(btns.length - 1, idx + 1)
    else if (e.key === 'ArrowLeft') next = Math.max(0, idx - 1)
    else if (e.key === 'ArrowDown') next = Math.min(btns.length - 1, idx + cols)
    else if (e.key === 'ArrowUp') {
      if (idx < cols) {
        e.preventDefault()
        e.stopPropagation()
        searchRef.current?.focus()
        return
      }
      next = Math.max(0, idx - cols)
    } else if (e.key === 'Home') next = 0
    else if (e.key === 'End') next = btns.length - 1
    else if (e.key.length === 1 && !e.ctrlKey && !e.metaKey && !e.altKey) {
      searchRef.current?.focus()
      return
    }

    if (next !== null) {
      e.preventDefault()
      e.stopPropagation()
      const el = btns[next]
      if (el) {
        el.focus()
        el.scrollIntoView?.({ block: 'nearest' })
      }
    }
  }

  const isSearching = query.trim().length > 0
  const shownPreview = preview ?? (isSearching && sections[0]?.items[0] ? sections[0].items[0] : null)
  const stop = (e: { stopPropagation: () => void }) => e.stopPropagation()
  const style: CSSProperties = {
    left: pos?.left ?? 8,
    top: pos?.top ?? 36,
    visibility: pos ? 'visible' : 'hidden',
  }

  return createPortal(
    <div
      ref={ref}
      className="emoji-picker"
      role="dialog"
      aria-label="Choose an emoji"
      style={style}
      onPointerDown={stop}
      onMouseDown={stop}
      onClick={stop}
      onContextMenu={e => { e.preventDefault(); e.stopPropagation() }}
    >
      <div className="ep-head">
        <div className="ep-search-wrap">
          <span className="ep-search-ic" aria-hidden="true"><SearchIcon fontSize="inherit" /></span>
          <input
            ref={searchRef}
            type="search"
            className="ep-search"
            value={query}
            onChange={e => { setQuery(e.target.value); setPreview(null) }}
            onKeyDown={onSearchKeyDown}
            placeholder="Search emoji…"
            aria-label="Search emoji"
            autoComplete="off"
            spellCheck={false}
          />
          {query && (
            <button
              type="button"
              className="ep-clear"
              aria-label="Clear search"
              title="Clear search"
              onClick={() => { setQuery(''); searchRef.current?.focus() }}
            >
              <CloseIcon fontSize="inherit" />
            </button>
          )}
        </div>
      </div>

      {!isSearching && (
        <div className="ep-tabs" role="tablist" aria-label="Emoji categories">
          {tabs.map(t => (
            <button
              key={t.id}
              type="button"
              role="tab"
              className={'ep-tab' + (activeTab === t.id ? ' on' : '')}
              aria-selected={activeTab === t.id}
              aria-label={t.label}
              title={t.label}
              onClick={() => jumpToTab(t.id)}
            >
              <TabIcon id={t.id} />
            </button>
          ))}
        </div>
      )}

      <div ref={bodyRef} className="ep-body" onScroll={onBodyScroll} onKeyDown={onGridKeyDown}>
        {sections.every(s => s.items.length === 0) ? (
          <div className="ep-empty">No emoji found</div>
        ) : (
          sections.map(sec => (
            <section
              key={sec.id}
              className="ep-sec"
              data-emoji-cat={sec.id}
              ref={el => { sectionRefs.current[sec.id] = el }}
            >
              <div className="ep-sec-h">{sec.label}</div>
              <div className="ep-grid" role="grid" aria-label={sec.label}>
                {sec.items.map((item, idx) => {
                  const canon = canonicalReactionEmoji(item.emoji)
                  const active = mine.has(canon)
                  const isTopHit = isSearching && idx === 0
                  return (
                    <button
                      key={item.key}
                      type="button"
                      className={'ep-cell' + (active ? ' mine' : '') + (isTopHit ? ' top-hit' : '')}
                      aria-pressed={active}
                      aria-label={active ? `Remove ${item.name} reaction` : `React with ${item.name}`}
                      title={item.name}
                      onMouseEnter={() => setPreview({ emoji: item.emoji, name: item.name })}
                      onFocus={() => setPreview({ emoji: item.emoji, name: item.name })}
                      onClick={e => { e.stopPropagation(); choose(item.emoji) }}
                    >
                      {item.emoji}
                    </button>
                  )
                })}
              </div>
            </section>
          ))
        )}
      </div>

      <div className="ep-foot">
        <div className="ep-prev">
          {shownPreview ? (
            <>
              <span className="ep-prev-em" aria-hidden="true">{shownPreview.emoji}</span>
              <span className="ep-prev-name">{shownPreview.name}</span>
            </>
          ) : (
            <span className="ep-prev-name dim">Choose an emoji</span>
          )}
        </div>
        <div className="ep-tones" role="radiogroup" aria-label="Skin tone">
          {SKIN_TONES.map(t => (
            <button
              key={t.id}
              type="button"
              role="radio"
              data-tone={t.id}
              className={'ep-tone' + (tone === t.id ? ' on' : '')}
              aria-checked={tone === t.id}
              aria-label={t.label}
              title={t.label}
              onClick={() => chooseTone(t.id)}
            >
              <span className="ep-tone-dot" style={{ background: t.swatch }} />
            </button>
          ))}
        </div>
      </div>
    </div>,
    doc.body,
  )
}
