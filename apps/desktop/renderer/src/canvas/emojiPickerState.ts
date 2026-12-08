// Pure state, search, recents, skin-tone, and clamping helpers for Orgtree's full emoji picker.
// Mirrors Hubchat's src/lib/emojiPicker.ts 1:1 (UX symmetry).
import {
  canonicalizeSingleEmoji,
  describeEmoji,
  getEmojiByChar,
  SKIN_TONES,
  type EmojiEntry,
} from './emojiData'

export const MAX_RECENT_EMOJIS = 24
export const RECENT_STORAGE_KEY = 'orgtree.emoji.recent'
export const TONE_STORAGE_KEY = 'orgtree.emoji.tone'

export interface StorageLike {
  getItem(key: string): string | null
  setItem(key: string, value: string): void
}

export interface AnchorRect {
  left: number
  right: number
  top: number
  bottom: number
}

function defaultStorage(): StorageLike | null {
  try {
    return typeof localStorage !== 'undefined' ? localStorage : null
  } catch {
    return null
  }
}

/** Load most-recent-first emoji list (up to 24), safe against private mode or corrupt data. */
export function loadRecentEmojis(storage: StorageLike | null = defaultStorage()): string[] {
  if (!storage) return []
  try {
    const raw = storage.getItem(RECENT_STORAGE_KEY)
    if (!raw) return []
    const parsed = JSON.parse(raw)
    if (!Array.isArray(parsed)) return []
    const out: string[] = []
    const seen = new Set<string>()
    for (const item of parsed) {
      if (typeof item !== 'string') continue
      const s = item.trim()
      if (!s || seen.has(s)) continue
      seen.add(s)
      out.push(s)
      if (out.length >= MAX_RECENT_EMOJIS) break
    }
    return out
  } catch {
    return []
  }
}

/** Record an emoji reaction add as most recent (deduped, capped at 24). */
export function recordRecentEmoji(emoji: string, storage: StorageLike | null = defaultStorage()): string[] {
  const clean = emoji.trim()
  if (!clean) return loadRecentEmojis(storage)
  const next = [clean, ...loadRecentEmojis(storage).filter(x => x !== clean)].slice(0, MAX_RECENT_EMOJIS)
  if (storage) {
    try {
      storage.setItem(RECENT_STORAGE_KEY, JSON.stringify(next))
    } catch {
      /* storage unavailable / quota */
    }
  }
  return next
}

/** Load preferred Fitzpatrick skin-tone index (0 = default yellow, 1..5 = light..dark). */
export function loadSkinTone(storage: StorageLike | null = defaultStorage()): number {
  if (!storage) return 0
  try {
    const raw = storage.getItem(TONE_STORAGE_KEY)
    if (raw == null) return 0
    const n = Number(raw)
    return Number.isInteger(n) && n >= 0 && n < SKIN_TONES.length ? n : 0
  } catch {
    return 0
  }
}

/** Persist preferred Fitzpatrick skin-tone index (0..5). Out-of-range values clamp to 0. */
export function saveSkinTone(tone: number, storage: StorageLike | null = defaultStorage()): number {
  const clean = Number.isInteger(tone) && tone >= 0 && tone < SKIN_TONES.length ? tone : 0
  if (storage) {
    try {
      storage.setItem(TONE_STORAGE_KEY, String(clean))
    } catch {
      /* storage unavailable / quota */
    }
  }
  return clean
}

function hasWordPrefix(text: string, token: string): boolean {
  let idx = text.indexOf(token)
  while (idx >= 0) {
    if (idx === 0 || !/[a-z0-9]/.test(text[idx - 1]!)) return true
    idx = text.indexOf(token, idx + 1)
  }
  return false
}

/** Match English CLDR short names and keywords (also accepts :shortcode: and literal emoji).
 *  When `query` is a single emoji accepted by the backend validator, returns that exact canonical
 *  emoji with `literal: true` and `tone: ''` so the saved skin tone never alters literal input. */
export function searchEmojis(
  query: string,
  entries: readonly EmojiEntry[],
  _toneIndex = 0,
): EmojiEntry[] {
  const trimmed = query.trim()
  if (!trimmed) return []

  const literalCanon = canonicalizeSingleEmoji(trimmed)
  if (literalCanon !== null) {
    const byChar = getEmojiByChar()
    const matched = byChar.get(literalCanon)
    if (matched) {
      return [
        {
          ...matched,
          emoji: literalCanon,
          tone: '',
          literal: true,
        },
      ]
    }
    const label = describeEmoji(literalCanon, byChar)
    return [
      {
        category: 'people',
        emoji: literalCanon,
        name: label,
        keywords: '',
        searchName: label.toLowerCase(),
        searchKeywords: '',
        tone: '',
        literal: true,
      },
    ]
  }

  const norm = trimmed
    .replace(/^:+|:+$/g, '')
    .replace(/[_-]+/g, ' ')
    .toLowerCase()
    .trim()
  const tokens = norm ? norm.split(/\s+/).filter(Boolean) : []
  if (!tokens.length) return []

  const ranked: { entry: EmojiEntry; score: number; order: number }[] = []
  for (let i = 0; i < entries.length; i++) {
    const e = entries[i]!

    let allMatch = true
    let worst = 0
    for (const tok of tokens) {
      let tier = -1
      if (e.searchName === norm && tokens.length === 1) tier = 1
      else if (e.searchName.startsWith(tok)) tier = 2
      else if (hasWordPrefix(e.searchName, tok)) tier = 3
      else if (e.searchName.includes(tok)) tier = 4
      else if (hasWordPrefix(e.searchKeywords, tok)) tier = 5
      else if (e.searchKeywords.includes(tok)) tier = 6
      if (tier < 0) {
        allMatch = false
        break
      }
      if (tier > worst) worst = tier
    }
    if (!allMatch) continue
    const score = e.searchName === norm ? 1 : e.searchName.startsWith(norm) ? Math.min(worst, 2) : worst
    ranked.push({ entry: e, score, order: i })
  }

  ranked.sort((a, b) => a.score - b.score || a.order - b.order)
  return ranked.map(r => r.entry)
}

/** Clamp full emoji picker popover strictly below the desktop titlebar and inside viewport edges. */
export function clampFullPickerRect(
  anchor: AnchorRect,
  picker: { width: number; height: number },
  viewport: { width: number; height: number },
  titlebarFloor = 36,
): { left: number; top: number } {
  const pad = 8
  const maxX = Math.max(pad, viewport.width - picker.width - pad)
  const left = Math.min(Math.max(pad, Math.round(anchor.left + (anchor.right - anchor.left - picker.width) / 2)), maxX)

  const above = anchor.top - picker.height - 6
  const below = anchor.bottom + 6
  const maxY = Math.max(titlebarFloor, viewport.height - picker.height - pad)
  let top: number
  if (above >= titlebarFloor) top = above
  else if (below + picker.height <= viewport.height - pad) top = below
  else top = Math.min(Math.max(titlebarFloor, below), maxY)
  return { left: Math.round(left), top: Math.round(Math.max(titlebarFloor, Math.min(top, maxY))) }
}
