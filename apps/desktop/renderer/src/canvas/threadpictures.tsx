// canvas/threadpictures.tsx — verified, bounded client cache, mark component, DOM mark builder and
// editor bus for hub thread pictures (Orgtree 4.9.1+, Mail hub 2.8.0+ `thread_pictures`). Mirrors
// netmentions.tsx: fetches on demand only when thread metadata advertises an active picture
// (`picture.sha256`), validates the returned sha256 against the requested metadata, and falls back
// to the default thread SVG mark (`RefMark`) whenever unset, removed, loading, or failed.
import { useEffect, useState, useSyncExternalStore } from 'react'
import { getThreadPicture, type OrgPicture } from '../api'
import type { HubThreadPictureMeta } from '../types'
import { hubThreadOf, onHubThreadsChanged, threadKey, threadPeer } from './hubthreads'
import { RefMark, createRefMarkEl } from './refmarks'

const RETRY_MS = 60_000
const OVERRIDE_MS = 30_000
const MAX_PICTURES = 256

interface CachedPicture {
  want: string
  data: string | null
  at: number
  failed: boolean
}

export interface ThreadPictureTarget {
  org: string
  peer: string
  name: string
  onSaved?: () => void
}

const pictures = new Map<string, CachedPicture>()
const overrides = new Map<string, { meta: HubThreadPictureMeta | null; at: number }>()
const pending = new Set<string>()
const listeners = new Set<() => void>()
const editorListeners = new Set<() => void>()
let version = 0
let editorTarget: ThreadPictureTarget | null = null
let hostCount = 0

function notify(): void {
  version++
  for (const fn of [...listeners]) fn()
}

function notifyEditor(): void {
  for (const fn of [...editorListeners]) fn()
}

onHubThreadsChanged((org) => {
  let touched = false
  const prefix = `${org}|`
  for (const [k, ov] of [...overrides]) {
    if (!k.startsWith(prefix)) continue
    const key = k.slice(prefix.length)
    const slash = key.indexOf('/')
    if (slash <= 0) continue
    const row = hubThreadOf(org, key.slice(0, slash), key.slice(slash + 1))
    const feedMeta = row?.picture ?? null
    if (ov.meta === null) {
      if (!feedMeta?.sha256) { overrides.delete(k); touched = true }
    } else if (feedMeta && feedMeta.revision >= ov.meta.revision) {
      overrides.delete(k); touched = true
    }
  }
  if (touched) notify()
})

const cacheKey = (org: string, contact: string, name: string): string => `${org}|${threadKey(contact, name)}`

function effectiveMeta(org: string, contact: string, name: string, explicit?: HubThreadPictureMeta | null): HubThreadPictureMeta | null {
  const k = cacheKey(org, contact, name)
  const ov = overrides.get(k)
  if (ov) {
    if (Date.now() - ov.at < OVERRIDE_MS) return ov.meta
    overrides.delete(k)
  }
  const meta = explicit !== undefined ? explicit : (hubThreadOf(org, contact, name)?.picture ?? null)
  return meta && meta.sha256 ? meta : null
}

function wantKey(meta: HubThreadPictureMeta | null): string | null {
  return meta?.sha256 ? `${meta.revision}:${meta.sha256}` : null
}

/** Current cached picture for `(org, contact, name)`, or `{ src: null, key: null }` when unset or not yet loaded. */
export function threadPicture(org: string, contact: string, name: string, explicit?: HubThreadPictureMeta | null): { src: string | null; key: string | null } {
  if (!org || !contact || !name) return { src: null, key: null }
  const meta = effectiveMeta(org, contact, name, explicit)
  const want = wantKey(meta)
  if (!want) return { src: null, key: null }
  const have = pictures.get(cacheKey(org, contact, name))
  if (have && have.want === want && have.data) return { src: have.data, key: want }
  return { src: null, key: null }
}

/** Fetch the verified PNG for `(org, contact, name)` once per `(revision, sha256)`; failures retry after 60 s. */
export function ensureThreadPicture(org: string, contact: string, name: string, explicit?: HubThreadPictureMeta | null): void {
  if (!org || !contact || !name) return
  const meta = effectiveMeta(org, contact, name, explicit)
  const want = wantKey(meta)
  const key = cacheKey(org, contact, name)
  if (!want) {
    if (pictures.delete(key)) notify()
    return
  }
  const have = pictures.get(key)
  const age = have ? Date.now() - have.at : Infinity
  if (have && have.want === want && !(have.failed && age >= RETRY_MS)) return
  if (pending.has(key)) return
  const peer = threadPeer(contact) || contact
  pending.add(key)
  getThreadPicture(org, peer, name).then((r) => {
    const pic = r?.picture
    const matches = !!pic?.data && !!pic.sha256 && (!meta?.sha256 || pic.sha256 === meta.sha256)
    const data = matches ? `data:image/png;base64,${pic!.data}` : null
    const latestWant = wantKey(effectiveMeta(org, contact, name, explicit))
    if (latestWant !== want) return
    pictures.set(key, { want, data, at: Date.now(), failed: false })
  }, () => {
    const latestWant = wantKey(effectiveMeta(org, contact, name, explicit))
    if (latestWant !== want) return
    pictures.set(key, { want, data: have?.want === want ? have.data : null, at: Date.now(), failed: true })
  }).finally(() => {
    pending.delete(key)
    while (pictures.size > MAX_PICTURES) pictures.delete(pictures.keys().next().value!)
    notify()
  })
}

/** Seed or clear the cache immediately after a local save or removal so every surface updates before the next poll. */
export function seedThreadPicture(org: string, contact: string, name: string, pic: OrgPicture | null): void {
  if (!org || !contact || !name) return
  const key = cacheKey(org, contact, name)
  if (!pic || !pic.sha256 || !pic.data) {
    overrides.set(key, { meta: null, at: Date.now() })
    pictures.delete(key)
  } else {
    const meta: HubThreadPictureMeta = { revision: pic.revision, sha256: pic.sha256, width: pic.width, height: pic.height, bytes: pic.bytes }
    const want = wantKey(meta)!
    overrides.set(key, { meta, at: Date.now() })
    pictures.set(key, { want, data: `data:image/png;base64,${pic.data}`, at: Date.now(), failed: false })
    while (pictures.size > MAX_PICTURES) pictures.delete(pictures.keys().next().value!)
  }
  notify()
}

export const subscribeThreadPictures = (fn: () => void): (() => void) => {
  listeners.add(fn)
  return () => { listeners.delete(fn) }
}
export const threadPicturesVersion = (): number => version

/** React hook: returns the verified data URL for a thread's picture, or null (fallback to default thread icon). */
export function useThreadPicture(org: string, contact: string, name: string, explicit?: HubThreadPictureMeta | null): string | null {
  useSyncExternalStore(subscribeThreadPictures, threadPicturesVersion, threadPicturesVersion)
  const meta = effectiveMeta(org, contact, name, explicit)
  const want = wantKey(meta)
  useEffect(() => {
    ensureThreadPicture(org, contact, name, explicit)
  }, [org, contact, name, want]) // eslint-disable-line react-hooks/exhaustive-deps
  return threadPicture(org, contact, name, explicit).src
}

/** React mark: renders the rounded-square thread picture when set and loaded, else the default `<RefMark kind="thread" />`. */
export function ThreadPictureMark({ org, peer, name, picture, className }: {
  org: string; peer: string; name: string; picture?: HubThreadPictureMeta | null; className?: string
}) {
  const src = useThreadPicture(org, peer, name, picture)
  const [failed, setFailed] = useState<string | null>(null)
  const shown = src && src !== failed ? src : null
  if (!shown) return <RefMark kind="thread" />
  return (
    <span className={'ref-mark ref-mark-thread thread-pic-mark' + (className ? ' ' + className : '')} aria-hidden="true">
      <img src={shown} alt="" draggable={false} onError={() => setFailed(shown)} />
    </span>
  )
}

/** Re-render hook for DOM chip walkers (`refmd.tsx` `useRefMd`) when any thread picture finishes loading. */
export function useThreadPictureState(): number {
  return useSyncExternalStore(subscribeThreadPictures, threadPicturesVersion, threadPicturesVersion)
}

/** Signature fragment for `refmd.tsx` `chipSig` (triggers fetch if needed, matching `hubChipSig`). */
export function threadMarkSig(org: string, contact: string, name: string): string {
  ensureThreadPicture(org, contact, name)
  return threadPicture(org, contact, name).key ?? ''
}

/** DOM mark for `@thread:` chips built outside React (`refmd.tsx`). Never parses markup; falls back to `createRefMarkEl`. */
export function createThreadMarkEl(doc: Document, org: string, contact: string, name: string): HTMLElement {
  ensureThreadPicture(org, contact, name)
  const { src } = threadPicture(org, contact, name)
  if (!src) return createRefMarkEl(doc, 'thread')
  const span = doc.createElement('span')
  span.className = 'ref-mark ref-mark-thread thread-pic-mark'
  span.setAttribute('aria-hidden', 'true')
  const img = doc.createElement('img')
  img.src = src
  img.alt = ''
  img.draggable = false
  img.addEventListener('error', () => {
    if (span.parentNode) span.replaceWith(createRefMarkEl(doc, 'thread'))
  })
  span.appendChild(img)
  return span
}

// ------------------------------------------------------------------ shared editor modal bus

export function openThreadPictureEditor(target: ThreadPictureTarget): void {
  editorTarget = target
  notifyEditor()
}

export function closeThreadPictureEditor(): void {
  if (!editorTarget) return
  editorTarget = null
  notifyEditor()
}

export function useThreadPictureEditor(): ThreadPictureTarget | null {
  return useSyncExternalStore(
    (fn) => { editorListeners.add(fn); return () => { editorListeners.delete(fn) } },
    () => editorTarget,
    () => null,
  )
}

export function registerThreadPictureHost(): () => void {
  hostCount++
  return () => { hostCount = Math.max(0, hostCount - 1) }
}

export const hasThreadPictureHost = (): boolean => hostCount > 0

/** Test hook: clear cached bytes, overrides, pending requests and open dialog. */
export function resetThreadPictures(): void {
  pictures.clear()
  overrides.clear()
  pending.clear()
  editorTarget = null
  notify()
  notifyEditor()
}
