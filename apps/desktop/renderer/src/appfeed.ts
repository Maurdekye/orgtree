/** One socket per renderer document, shared by every app-wide consumer. */
import { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react'
import { AppFeedConnection } from '../../../../packages/contracts/app-feed-connection'
import type { AppSnapshot } from '../../../../packages/contracts/app-feed'
import { req } from './api'
import { onLiveBump } from './livebus'
import { noteStallTrigger } from './stallactions'

const listeners = new Set<() => void>()
let revision = 0
const connection = new AppFeedConnection({
  copy: () => req<AppSnapshot>('/api/app/records'),
  socket(receive, closed) {
    const protocol = location.protocol === 'https:' ? 'wss:' : 'ws:'
    const socket = new WebSocket(`${protocol}//${location.host}/api/app/ws`)
    socket.onmessage = event => { noteStallTrigger('app-feed'); receive(String(event.data)) }
    socket.onclose = closed
    socket.onerror = () => socket.close()
    return socket
  },
  changed() { runValueHooks(); revision++; for (const listener of listeners) listener() },
})

/** Module registries that render paths read synchronously (the runtime tier
 *  registries the providers payload fills) are refreshed HERE, before any
 *  consumer re-renders. Filled from a component effect instead, they lag one
 *  render: a list memoised on the payload (Quick chat's model menu) was then
 *  computed from the previous registry and kept a newly offered language-
 *  server model out until a restart (user report 2026-10-10). */
const valueHooks: { key: string; last: unknown; fn: (value: unknown) => void }[] = []
export function onAppValue(key: string, fn: (value: unknown) => void): void {
  valueHooks.push({ key, last: undefined, fn })
}
function runValueHooks() {
  for (const hook of valueHooks) {
    const entry = connection.state.values.get(hook.key)
    if (entry === hook.last) continue
    hook.last = entry
    try { hook.fn(entry?.value?.value ?? null) } catch { /* a registry must never break the feed */ }
  }
}
function subscribe(listener: () => void) {
  listeners.add(listener)
  connection.start()
  return () => {
    listeners.delete(listener)
    if (!listeners.size) connection.stop()
  }
}
/** A plain subscription for code outside React (EPIC Mode's director, while
 *  it is on): `fn` runs after every feed change until the returned function
 *  stops it. Same contract as a hook's subscription, so the last one out
 *  stops the shared connection exactly as an unmounting view does. */
export function watchAppFeed(fn: () => void): () => void { return subscribe(fn) }
/** One app-feed value as it stands, outside React. */
export function appValueNow<T>(key: string): T | undefined { return connection.state.value<T>(key) }
/** Every active org's notices as they stand (the cross-org attention
 *  projection native notifications come from), outside React; `current`
 *  says whether they are a complete copy yet. */
export function appNoticesNow(): { current: boolean; notices: unknown[] } {
  return { current: connection.status === 'current', notices: connection.state.allNotices() }
}
const inactive = () => () => {}
const snapshot = () => revision

export function useAppFeed(active = true) {
  const version = useSyncExternalStore(active ? subscribe : inactive, snapshot, snapshot)
  const refresh = useCallback(() => connection.refresh(), [])
  return { state: connection.state, status: connection.status, error: connection.error,
    version, refresh }
}

/** ONE KEY'S SUBSCRIPTION. The feed's `revision` moves on EVERY frame: any organization's notices,
 *  summary or working count, any account's usage. A component that reads one value re-rendered on
 *  all of them, and `App` (usage peeks) and `OrgCanvas` (providers, accounts) read values — so every
 *  feed frame re-rendered the whole canvas (perf check 4.8.0, 2026-12-01: 97% of the user's stall
 *  time was in a window re-rendering for feed frames it did not show). The snapshot here is what the
 *  reader can see: the connection's status/error, the epoch and this key's own stamp. An entry is
 *  replaced only when its frame is newer (`AppFeedState.put`), so an unchanged stamp is an
 *  unchanged value. */
function keySnapshot(key: string): string {
  const entry = connection.state.values.get(key)
  return `${connection.status}|${connection.error ?? ''}|${connection.state.epoch ?? ''}|${entry?.seq ?? -1}`
}
export function useAppKey(key: string, active = true) {
  const get = useCallback(() => keySnapshot(key), [key])
  const stamp = useSyncExternalStore(active ? subscribe : inactive, get, get)
  const refresh = useCallback(() => connection.refresh(), [])
  return { state: connection.state, status: connection.status, error: connection.error,
    version: stamp, refresh }
}

/** The values (providers, accounts, usage…) as a whole, without the per-organization frames: moves
 *  when any VALUE changes, not on an organization's notices, summary or working count. For readers
 *  whose answer depends on the machine's accounts and usage, not on what an organization is doing
 *  (staffing availability). */
function valuesSnapshot(): string {
  let stamp = `${connection.status}|${connection.state.epoch ?? ''}`
  for (const [key, entry] of connection.state.values) stamp += `|${key}=${entry.seq}`
  return stamp
}
export function useAppValuesVersion(): string {
  return useSyncExternalStore(subscribe, valuesSnapshot, valuesSnapshot)
}

/** Narrow notices subscription for native desktop notifications: moves only on
 *  connection/registry state or an active organization's notice sequence, never
 *  on org summaries, working counts, or app values. */
function noticesSnapshot(): string {
  const reg = connection.state.registry
  let stamp = `${connection.status}|${connection.error ?? ''}|${connection.state.epoch ?? ''}|${reg?.cursor.rev ?? -1}`
  for (const row of reg?.records ?? []) {
    if (row.body.state !== 'active') continue
    const entry = connection.state.notices.get(row.id)
    stamp += `|${row.id}:${row.body.slug}:${row.body.org_uuid}:${entry?.value?.org_uuid === row.body.org_uuid ? 1 : 0}:${entry?.seq ?? -1}`
  }
  return stamp
}
export function useAppNoticesFeed(active = true) {
  const version = useSyncExternalStore(active ? subscribe : inactive, noticesSnapshot, noticesSnapshot)
  const refresh = useCallback(() => connection.refresh(), [])
  return { state: connection.state, status: connection.status, error: connection.error,
    version, refresh }
}

/** Narrow organization-list subscription: when `detail` is false (the org list
 *  is closed), tracks only connection state and registry membership — ignoring
 *  every org_summary, working count, org_notices and value frame. When `detail`
 *  is true (list open), tracks summaries and working counts too, still ignoring
 *  org_notices and values. */
function orgRegistrySnapshot(): string {
  const reg = connection.state.registry
  return `${connection.status}|${connection.error ?? ''}|${connection.state.epoch ?? ''}|${reg?.cursor.rev ?? -1}`
}
function orgListSnapshot(): string {
  const reg = connection.state.registry
  let stamp = `${connection.status}|${connection.error ?? ''}|${connection.state.epoch ?? ''}|${reg?.cursor.rev ?? -1}`
  for (const row of reg?.records ?? []) {
    if (row.body.state === 'trashed') continue
    const s = connection.state.summaries.get(row.id)
    const w = connection.state.working.get(row.id)
    stamp += `|${row.id}:${s?.seq ?? -1}:${w?.seq ?? -1}`
  }
  return stamp
}
export function useAppOrgsFeed(detail: boolean, active = true) {
  const get = detail ? orgListSnapshot : orgRegistrySnapshot
  const version = useSyncExternalStore(active ? subscribe : inactive, get, get)
  const refresh = useCallback(() => connection.refresh(), [])
  return { state: connection.state, status: connection.status, error: connection.error,
    version, refresh }
}

/** Narrow cross-organization activity subscription for `<ActiveAgentSummary>`:
 *  moves only when another active organization's non-zero working count or its
 *  display name changes. */
function orgActivitySnapshot(excludeSlug: string | undefined): string {
  const reg = connection.state.registry
  if (connection.status !== 'current' || !reg) return `${connection.status}|`
  let stamp = 'current'
  for (const row of reg.records) {
    if (row.body.state !== 'active' || row.body.slug === excludeSlug) continue
    const w = connection.state.working.get(row.id)?.value?.working
    if (typeof w === 'number' && w > 0) {
      const name = connection.state.summary(row.body)?.name || row.body.slug
      stamp += `|${row.body.slug}=${name}:${w}`
    }
  }
  return stamp
}
export function useAppOrgActivity(excludeSlug: string | undefined, active = true): {
  current: boolean
  orgs: { slug: string; name: string; working: number }[]
} {
  const get = useCallback(() => orgActivitySnapshot(excludeSlug), [excludeSlug])
  const stamp = useSyncExternalStore(active ? subscribe : inactive, get, get)
  return useMemo(() => {
    if (!active || !stamp.startsWith('current')) return { current: false, orgs: [] }
    const reg = connection.state.registry
    const orgs: { slug: string; name: string; working: number }[] = []
    for (const row of reg?.records ?? []) {
      if (row.body.state !== 'active' || row.body.slug === excludeSlug) continue
      const w = connection.state.working.get(row.id)?.value?.working
      if (typeof w === 'number' && w > 0) {
        orgs.push({
          slug: row.body.slug,
          name: connection.state.summary(row.body)?.name || row.body.slug,
          working: w,
        })
      }
    }
    return { current: true, orgs }
  }, [active, stamp, excludeSlug])
}

export function useAppValue<T>(key: string, active = true): T | undefined {
  return useAppKey(key, active).state.value<T>(key)
}

/** Pushed app values with an explicit manual refresh. Only an older/switched-off
 * engine gets the legacy timer; a disconnected capable feed retains its value
 * and reconnects through the shared connection. */
export function useAppReadout<T>(key: string, fetcher: (force?: boolean) => Promise<T>,
  member?: string, liveBumps = false) {
  const feed = useAppKey(key)
  const entry = feed.state.values.get(key)
  const whole = entry?.value?.value
  const pushed = member === undefined ? whole as T | undefined
    : (whole as Record<string, T> | undefined)?.[member]
  const token = `${feed.state.epoch}:${entry?.seq ?? -1}:${key}:${member ?? ''}`
  const current = useRef(token)
  current.current = token
  const fetchRef = useRef(fetcher)
  fetchRef.current = fetcher
  const [manual, setManual] = useState<{ token: string; value: T } | null>(null)
  const [pending, setPending] = useState(false)
  const [failure, setFailure] = useState<string | null>(null)
  const inFlight = useRef<Promise<void> | null>(null)
  const alive = useRef(false)
  useEffect(() => { alive.current = true; return () => { alive.current = false } }, [])
  const refresh = useCallback((force = false): Promise<void> => {
    if (inFlight.current) return inFlight.current
    const started = current.current
    setPending(true)
    setFailure(null)
    const request = Promise.resolve().then(() => fetchRef.current(force)).then(value => {
      if (alive.current && current.current === started) setManual({ token: started, value })
    }).catch((error: unknown) => {
      if (alive.current && current.current === started)
        setFailure(error instanceof Error ? error.message : String(error))
    }).finally(() => {
      inFlight.current = null
      if (alive.current) setPending(false)
    })
    inFlight.current = request
    return request
  }, [])
  useEffect(() => {
    if (feed.status !== 'unsupported') return
    void refresh()
    const timer = setInterval(() => { void refresh() }, 60000)
    const off = liveBumps ? onLiveBump(() => { void refresh() }) : () => {}
    return () => { clearInterval(timer); off() }
  }, [feed.status, key, member, refresh, liveBumps])
  const value = manual?.token === token ? manual.value : pushed ?? null
  return { value, pending: pending || (value === null && feed.status === 'connecting'),
    failure: failure ?? (value === null ? feed.error : null), refresh }
}

export function useAppRead<T>(key: string, fetcher: () => Promise<T>): T | null {
  return useAppReadout(key, fetcher, undefined, true).value
}
