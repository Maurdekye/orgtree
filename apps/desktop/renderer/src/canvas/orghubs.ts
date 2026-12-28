// The hubs of an organization on screen, for a card in a chat (canvas/invitecard.tsx). A store of its own and not a
// context: every open desk would be drawn again for each change of the tree. It publishes only what a card shows.
import { useCallback, useEffect, useSyncExternalStore } from 'react'
import { getOwnHubAddresses } from '../api'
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

const NONE: readonly string[] = []
let own: readonly string[] = NONE, askedAt = 0
/** Where this computer's own hub answers, by its settings (App settings > Mail hub): an organization uses it at the local
 *  address, an invite names one that others reach. Asked of the engine only while `wanted`, at most once a minute. */
export function useOwnHubAddresses(wanted: boolean): readonly string[] {
  useEffect(() => {
    if (!wanted || Date.now() - askedAt < 60_000) return
    askedAt = Date.now()
    getOwnHubAddresses().then(at => {
      own = at
      subs.forEach(fn => fn())
    }).catch(() => { askedAt = 0 })
  }, [wanted])
  return useSyncExternalStore(subscribe, () => own)
}
