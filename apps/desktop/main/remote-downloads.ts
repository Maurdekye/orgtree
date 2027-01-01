// remote-downloads.ts — the downloads of the Files panel (a scratch folder of a remote
// organization; docs/rust-engine/remote-org.md, "The Files panel").
//
// A download is a plain link in the window, as every file link of the app is, and Electron
// saves it: its own Save dialog asks where. This module only does two things for the links
// of the Files panel: the dialog starts in the Downloads folder with the file's name, and
// the window that asked is told how far the download is, and can stop it.
//
// Nothing else is touched: a download from any other address is left exactly as it was.
import path from 'node:path'
import { isEngineFileDownloadUrl } from './policy'

/** What the window is told (`remote-file-download`; the renderer's remotefiles.ts reads it). */
export interface DownloadNews {
  id: string; name: string; received: number; total: number
  state: 'progressing' | 'completed' | 'cancelled' | 'interrupted'
  /** HTTP error status when the engine refused the download request itself (`>= 400`). */
  status?: number
}

/** The part of Electron's `DownloadItem` used here. */
export interface ItemLike {
  getURL(): string
  getFilename(): string
  getReceivedBytes(): number
  getTotalBytes(): number
  getSavePath(): string
  setSaveDialogOptions(options: { title?: string; defaultPath?: string }): void
  cancel(): void
  on(event: 'updated', listener: (event: unknown, state: 'progressing' | 'interrupted') => void): unknown
  once(event: 'done', listener: (event: unknown, state: 'completed' | 'cancelled' | 'interrupted') => void): unknown
}

/** The part of a window's web contents used here. */
export interface ContentsLike { id: number; isDestroyed(): boolean; send(channel: string, ...args: unknown[]): void }

export interface ResponseStartedDetails {
  url: string
  method: string
  statusCode: number
  resourceType: string
  webContentsId?: number
}

export interface SessionLike {
  on(event: 'will-download', listener: (event: unknown, item: ItemLike, contents: ContentsLike) => void): unknown
  webRequest?: {
    onResponseStarted(listener: (details: ResponseStartedDetails) => void): unknown
  }
}

/** Is this the address of a file download (Files panel, delivered file, export, docket attachment/artifact, or feed file) of this app's own engine? */
export function isFilesDownload(url: string, origin: string): boolean {
  return isEngineFileDownloadUrl(url, origin)
}

/** How often, at most, a running download tells its window where it is. */
const TELL_EVERY_MS = 250
/** How long an HTTP refusal stays paired with its immediate `will-download` event. */
const REFUSAL_TTL_MS = 15_000
const MAX_REFUSAL_KEYS = 64

/** Watch `session` for the engine's file downloads. `origin` is the engine's address now,
 *  `downloads` the folder the Save dialog starts in, and `ownerOf` maps a popped-out window's
 *  contents back to its owning main window (which holds the preload bridge). The answer stops
 *  a download for the window that began it (and for no other). */
export function watchRemoteFileDownloads(session: SessionLike, origin: () => string, downloads: () => string,
  now: () => number = Date.now,
  ownerOf?: (contents: ContentsLike) => ContentsLike | undefined): { cancel(id: string, contentsId: number): boolean } {
  const running = new Map<string, { item: ItemLike; contents: ContentsLike }>()
  const refused = new Map<string, { status: number; at: number }[]>()
  let serial = 0
  const pruneRefused = (at: number) => {
    for (const [key, list] of refused) {
      const live = list.filter(entry => at - entry.at <= REFUSAL_TTL_MS)
      if (live.length) refused.set(key, live)
      else refused.delete(key)
    }
    while (refused.size > MAX_REFUSAL_KEYS) {
      const oldest = refused.keys().next().value
      if (oldest === undefined) break
      refused.delete(oldest)
    }
  }
  // Chromium still fires `will-download` (and opens a Save dialog) on a 4xx/5xx GET download
  // response; catching the refusal here lets `will-download` cancel it before any Save dialog
  // opens and tell the owning window why it failed.
  session.webRequest?.onResponseStarted(details => {
    if (details.method !== 'GET' || details.resourceType !== 'other' || !isFilesDownload(details.url, origin())) return
    const key = `${details.webContentsId ?? -1}\0${details.url}`
    if (details.statusCode >= 200 && details.statusCode < 400) {
      refused.delete(key)
      return
    }
    if (details.statusCode >= 400) {
      const at = now()
      pruneRefused(at)
      const list = refused.get(key) ?? []
      list.push({ status: details.statusCode, at })
      refused.set(key, list)
    }
  })
  session.on('will-download', (_event, item, contents) => {
    const url = item.getURL()
    if (!isFilesDownload(url, origin())) return
    const target = ownerOf?.(contents) ?? contents
    const id = `dl-${++serial}`
    // a name and nothing of a path, whatever the answer's header said (review F-5)
    const last = path.win32.basename(path.posix.basename(item.getFilename()))
    const name = last && last !== '.' && last !== '..' ? last : 'download'
    const tell = (state: DownloadNews['state'], status?: number) => {
      if (target.isDestroyed()) return
      const news: DownloadNews = {
        id, name, received: item.getReceivedBytes(), total: item.getTotalBytes(), state,
        ...(status !== undefined ? { status } : {}),
      }
      target.send('desktop:event', { type: 'remote-file-download', data: news })
    }
    const at = now()
    pruneRefused(at)
    const key = `${contents.id}\0${url}`
    const pending = refused.get(key)
    const failure = pending?.shift()
    if (pending && !pending.length) refused.delete(key)
    if (failure) {
      item.cancel()
      tell('interrupted', failure.status)
      return
    }
    item.setSaveDialogOptions({ title: `Save ${name}`, defaultPath: path.join(downloads(), name) })
    let announced = false, told = 0
    running.set(id, { item, contents: target })
    item.on('updated', (_e, state) => {
      // nothing is said before the user chose where it goes: a Save dialog closed with
      // Cancel is no download at all
      if (state !== 'progressing' || !item.getSavePath()) return
      const stamp = now()
      if (announced && stamp - told < TELL_EVERY_MS) return
      announced = true; told = stamp
      tell('progressing')
    })
    item.once('done', (_e, state) => {
      running.delete(id)
      if (announced || state === 'completed' || state === 'interrupted') tell(state)
    })
  })
  return {
    cancel(id, contentsId) {
      const found = running.get(id)
      if (!found || found.contents.id !== contentsId) return false
      found.item.cancel()
      return true
    },
  }
}
