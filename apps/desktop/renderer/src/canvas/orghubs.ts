// The hubs of an organization on screen, for a card in a chat (canvas/invitecard.tsx). A store of its own and not a
// context: every open desk would be drawn again for each change of the tree. It publishes only what a card shows.
import { useCallback, useSyncExternalStore } from 'react'
import type { NetHub } from '../types'

const held = new Map<string, { key: string; hubs: readonly NetHub[] }>()
const subs = new Set<() => void>()
const subscribe = (fn: () => void) => { subs.add(fn); return () => { subs.delete(fn) } }
const shown = (h: NetHub) => [h.id, h.address, h.name, h.version, h.enabled, h.connected, h.error, h.token_error, h.token_error_detail]

export function publishOrgHubs(slug: string, hubs: readonly NetHub[] | null | undefined): void {
  if (!hubs) return
  const key = JSON.stringify(hubs.map(shown))
  if (held.get(slug)?.key === key) return
  held.set(slug, { key, hubs })
  subs.forEach(fn => fn())
}
/** null: not known here, and nothing is concluded from it. */
export const useOrgHubs = (slug: string): readonly NetHub[] | null =>
  useSyncExternalStore(subscribe, useCallback(() => held.get(slug)?.hubs ?? null, [slug]))
