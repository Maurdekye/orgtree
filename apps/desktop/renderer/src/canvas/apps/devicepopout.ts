// canvas/apps/devicepopout.ts — which custom app panels THIS DEVICE shows popped out.
//
// USER 2026-12-12 09:22:23Z md0d597297633: a panel popped out on the PC also opened as a native window in the Orgtree on
// the Steam Frame, connected to the same organization. Ruling 09:24:53Z mcf548e5c08c7 "Pop-outs per device": popping out
// is the device's own; other desktops leave the panel as they had it. A panel's open state and its centered/pinned
// placement stay the engine's shared record; whether it is in its own window here lives in this origin's storage, so it
// is the same for every window of this desktop and survives a restart (a popped-out panel that is opened again goes back
// to its window, USER 2026-10-27 m1a23cd457070), and no other device ever reads it.
//
// An agent can still set the record's placement to popout (orgtree_apps). That opens on the engine host's own desktop
// only: a desktop that opens the organization from a remote engine (docs/rust-engine/remote-org.md) keeps showing the
// panel where it last showed it (lastDocked below: pinned at the same place, or centered), centered only when it never
// saw another placement; until this desktop knows its connection list it treats nobody's record as its own.
import { useSyncExternalStore } from 'react'
import { onAppValue } from '../../appfeed'
import type { RemoteView } from '../../remotes'
import type { AppPlacement } from './types'

const KEY = 'orgtree.apps.popout.'
const listeners = new Set<() => void>()
const notify = () => { for (const fn of listeners) fn() }
const subscribe = (fn: () => void) => { listeners.add(fn); return () => { listeners.delete(fn) } }
// Storage can be missing or refuse (a sandboxed window): this window then remembers on its own until it closes.
const fallback = new Set<string>()
const id = (slug: string, panel: string) => KEY + slug + '/' + panel

/** Whether this device shows the panel popped out. Read from storage each time, so every window agrees. */
export function devicePopout(slug: string, panel: string): boolean {
  try { return localStorage.getItem(id(slug, panel)) === '1' } catch { return fallback.has(id(slug, panel)) }
}
/** This device pops the panel out, or brings it back; nothing is written to the organization. */
export function setDevicePopout(slug: string, panel: string, out: boolean): void {
  if (devicePopout(slug, panel) === out) return
  const k = id(slug, panel)
  try { if (out) localStorage.setItem(k, '1'); else localStorage.removeItem(k) } catch { if (out) fallback.add(k); else fallback.delete(k) }
  notify()
}
export function useDevicePopout(slug: string, panel: string): boolean {
  return useSyncExternalStore(subscribe, () => devicePopout(slug, panel), () => false)
}
// The placement this desktop last showed the panel at while its record did not say popout. An agent's popout record
// carries no placement of its own for a desktop that does not open it (a remote client): that desktop keeps showing the
// panel where it was, pinned at the same place or centered (@coordinator-opus ruling 2026-12-12 m06ebcaa35ff3), and is
// centered only when it never saw another placement. Kept in this origin's storage, as the pop-out is.
const DOCKED = 'orgtree.apps.docked.'
const dockedFallback = new Map<string, string>()
export function lastDocked(slug: string, panel: string): AppPlacement | null {
  const k = DOCKED + slug + '/' + panel
  let raw: string | null
  try { raw = localStorage.getItem(k) } catch { raw = dockedFallback.get(k) ?? null }
  try { const p = raw ? JSON.parse(raw) as AppPlacement : null; return p && (p.mode === 'float' || p.mode === 'window') ? p : null } catch { return null }
}
export function rememberDocked(slug: string, panel: string, placement: AppPlacement): void {
  if (placement.mode === 'popout') return
  const k = DOCKED + slug + '/' + panel, raw = JSON.stringify(placement)
  try { if (localStorage.getItem(k) !== raw) localStorage.setItem(k, raw) } catch { dockedFallback.set(k, raw) }
}
// another window of this desktop changed it
if (typeof window !== 'undefined') window.addEventListener('storage', e => { if (e.key === null || e.key.startsWith(KEY)) notify() })

// The organizations this desktop opens from a remote engine, from the connection list the shell's feed keeps (read
// here without opening the feed, as mentionwrap.tsx reads its setting). null until the list has come.
let remoteAliases: Set<string> | null = null
onAppValue('remotes', value => {
  remoteAliases = new Set(Array.isArray(value) ? (value as RemoteView[]).flatMap(r => r.orgs.map(o => o.alias)) : [])
  notify()
})
const hostSnapshot = (slug: string) => remoteAliases === null ? 'unknown' : remoteAliases.has(slug) ? 'remote' : 'host'
/** Whether this desktop is the engine host's own for `slug`: false for a remote organization, and false until known. */
export function useEngineHostDesktop(slug: string): boolean {
  return useSyncExternalStore(subscribe, () => hostSnapshot(slug), () => 'unknown') === 'host'
}
