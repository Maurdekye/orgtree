import type { MailReaction } from '../types'
import type { MailRow } from './shared'

export const QUICK_REACTION_EMOJIS: readonly string[] = []

export interface ReactionGroup {
  emoji: string
  display: string
  count: number
  mine: boolean
  actors: readonly { by: string; actor_kind: string; actor_id: string; at: string }[]
  tooltip: string
}

export function canonicalReactionEmoji(raw: string): string {
  return raw
}

export function displayReactionEmoji(raw: string): string {
  return raw
}

export function groupReactions(
  _reactions?: readonly MailReaction[],
  _ownActorKind = 'user',
  _ownActorId = '@user',
): ReactionGroup[] {
  return []
}

export function canUserReactToMail(
  _m: MailRow,
  _opts?: { local?: boolean; system?: boolean; readonly?: boolean },
): boolean {
  return false
}

export function quickReactionStrip(
  _reactions: readonly MailReaction[] | undefined,
  _onPick: (emoji: string, active: boolean) => void,
) {
  return { kind: 'reactions' as const, emojis: [], onPick: _onPick }
}

export function ReactionBar(_props: {
  reactions?: readonly MailReaction[]
  align?: 'start' | 'end'
  compact?: boolean
  readonly?: boolean
  showAdd?: boolean
  onToggle?: (emoji: string, currentlyMine: boolean) => void
  onAddClick?: (anchor: HTMLElement) => void
  busyEmoji?: string | null
}) {
  return null
}

export function ReactionPicker(_props: {
  anchor: HTMLElement | null
  reactions?: readonly MailReaction[]
  onPick: (emoji: string, currentlyMine: boolean) => void
  onClose: () => void
}) {
  return null
}
