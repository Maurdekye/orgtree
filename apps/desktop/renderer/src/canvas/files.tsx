import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react'
import { useCheckWhenShort } from './loadmore'
import { fileUrl, getDeliveredFiles, type DeliveredFile, type DeliveredFilesPage } from '../api'
import { onLiveBump } from '../livebus'
import { useOrgRecordCursor } from '../recordsession'
import { DownloadIcon } from '../icons'
import { fmtBytes, isImg } from './img'
import { openLightbox } from './lightbox'
import { FileDownload } from './filedownload'
import { SentFileCard } from './filecard'
import { isInviteFile } from './invitecard'
import { mediaFormat } from './media'
import { useSurfaceFeed } from '../lib/surfacefeed'

/** Bounded retained deliveries; the API is newest-first, the list reads upwards. */
export function AgentFilesView({ slug, nid }: { slug: string; nid: string }) {
  const cursor = useOrgRecordCursor(slug)
  const [page, setPage] = useState<DeliveredFilesPage | null>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const identity = useRef(0), inFlight = useRef(false), pendingLive = useRef(false)
  const current = useRef<DeliveredFilesPage | null>(null)
  const scroller = useRef<HTMLDivElement | null>(null)
  const older = useRef<() => void>(() => {})
  // THE FEED FOLLOWS ITS NEWEST FILE through the follow-bottom module every feed shares (lib/followbottom.ts;
  // docs/agents/desktop-and-renderer.md, "Feeds that follow their newest item"; user 2026-12-08 mf364dac5fa5f).
  // The module alone writes this list's scrollTop: at the end it keeps the newest file in view, and while the
  // reader reads it keeps the row they are on where it was (an older page landing above, a picture loading). It
  // took over from a position rule (within 24 px of the end counted as following, so a small scroll up was pulled
  // back by the next file), a place put back once per page with no size observer, and a Refresh that always went
  // to the newest file.
  const feed = useSurfaceFeed({ identity: `${slug}/${nid}`, rows: 'li[data-delivery-id]', rowId: row => row.dataset.deliveryId ?? '',
    onScroll: () => { const host = scroller.current; if (host && host.scrollTop <= 48) older.current() } })
  const { scroller: bindScroller, content: bindContent, open: openFeed, changed: feedChanged } = feed
  const setScroller = useCallback((el: HTMLDivElement | null) => { scroller.current = el; bindScroller(el) }, [bindScroller])
  const placed = useRef(false), listed = useRef<Set<string>>(new Set())
  const load = useCallback(async (mode: 'reset' | 'older' | 'live' = 'reset'): Promise<void> => {
    if (inFlight.current) { if (mode === 'live') pendingLive.current = true; return }
    const before = mode === 'older' ? current.current?.next_cursor : undefined
    if (mode === 'older' && !before) return
    const request = identity.current
    inFlight.current = true; setBusy(true); setError('')
    try {
      let result = await getDeliveredFiles(slug, nid, before ?? undefined)
      if (request !== identity.current) return
      const previous = current.current
      // Catch up a burst larger than one page before joining retained history.
      if (mode === 'live' && previous?.files.length) {
        const known = new Set(previous.files.map(file => file.delivery_id))
        while (result.next_cursor && !result.files.some(file => known.has(file.delivery_id))) {
          const older = await getDeliveredFiles(slug, nid, result.next_cursor)
          if (request !== identity.current) return
          result = { ...older, files: uniqueFiles([...result.files, ...older.files]) }
        }
      }
      const next = mode === 'older' ? { ...result, files: uniqueFiles([...(previous?.files ?? []), ...result.files]) }
        : mode === 'live' && previous?.files.length ? { ...previous, files: uniqueFiles([...result.files, ...previous.files]) }
          : result
      current.current = next; setPage(next)
    } catch (e) {
      if (request === identity.current) setError(e instanceof Error ? e.message : String(e))
    } finally {
      if (request === identity.current) {
        inFlight.current = false; setBusy(false)
        if (pendingLive.current) { pendingLive.current = false; void load('live') }
      }
    }
  }, [slug, nid])
  older.current = () => { void load('older') }
  const recordRead = useRef({ load, cursor })
  // After the commit, before paint: the first page is the feed's first placement (at its newest file), every later
  // one a change of its rows. `arrived`: the files that are new at the end, which make the pill show for a reader
  // close above them. What a row lays out later (its picture) reaches the module through its own size observer.
  useLayoutEffect(() => {
    if (!page) { placed.current = false; listed.current = new Set(); return }
    const ids = page.files.map(file => file.delivery_id), arrived: string[] = []
    for (const id of ids) { if (listed.current.has(id)) break; arrived.push(id) }
    listed.current = new Set(ids)
    if (placed.current) feedChanged({ arrived })
    else { placed.current = true; openFeed() }
  }, [page, openFeed, feedChanged])
  useEffect(() => {
    ++identity.current; inFlight.current = false; pendingLive.current = false
    current.current = null; setPage(null)
    void load()
    const off = onLiveBump(() => { void load('live') })
    return () => { ++identity.current; off() }
  }, [load])
  useEffect(() => {
    const previous = recordRead.current
    recordRead.current = { load, cursor }
    // Record-mode WS commits intentionally bypass the legacy live bump. Keep
    // the mounted history and scroll ownership; runtime-only frames keep R.
    if (cursor && previous.load === load && previous.cursor !== cursor) void load('live')
  }, [load, cursor])
  // older files load near the top on scroll; a page too short to scroll (nothing above to reach) reads on as pages land or
  // the box resizes (loadmore.ts useCheckWhenShort; USER 2026-12-04 "check that this isnt broken anywhere else")
  const olderOn = (host: HTMLElement) => { if (host.clientHeight > 0 && host.scrollHeight <= host.clientHeight + 1) void load('older') }
  useCheckWhenShort(scroller, page?.next_cursor && !error ? `${page.next_cursor}:${page.files.length}` : null, olderOn)
  return <section className="agent-files" aria-label={`${nid}'s files`}>
    <div className="agent-files-head"><span className="dim">Delivered files</span>
      {/* Refresh reads the newest files again. A reader up in the list keeps their place and every page they have
          loaded (the newest page is joined to it, as a live arrival is); at the newest file the list starts over
          from its first page. It used to start over and go to the newest file wherever the reader was. */}
      <button disabled={busy} onClick={() => void load(feed.following ? 'reset' : 'live')}>Refresh</button></div>
    {error && <p role="alert">Could not load files: {error}</p>}
    {/* the frame the jump pill floats in: a sibling of the scroller, so showing it adds no row and no scroll height */}
    <div className="agent-files-wrap">
    <div className="agent-files-scroll" ref={setScroller}>
      {busy && <p role="status" className="dim agent-files-loading">Loading files…</p>}
      {page?.files.length === 0 && <p className="dim">No delivered files yet.</p>}
      <ol className="agent-files-list" ref={bindContent}>{[...(page?.files ?? [])].reverse().map(file => {
        const href = fileUrl(slug, nid, file.path)
        return <li key={file.delivery_id} data-delivery-id={file.delivery_id}>
          <FileDownload className="agent-file-name" href={href} name={file.name}
            title={file.note ? `${file.name}\n${file.note}` : file.name}>{file.name}</FileDownload>
          <span className="dim agent-file-size">{fmtBytes(file.bytes)}</span>
          <time className="dim" dateTime={file.at} title={file.at}>{new Date(file.at).toLocaleString([], { dateStyle: 'short', timeStyle: 'short' })}</time>
          {isImg(file.name) && <button className="agent-file-view" title="View image"
            aria-label={`View ${file.name}`} onClick={e => openLightbox(href, { name: file.name, download: href }, e.currentTarget.ownerDocument)}>View</button>}
          <FileDownload className="agent-file-download" href={href} name={file.name}
            title="Download" ariaLabel={`Download ${file.name}`}><DownloadIcon fontSize="inherit" /></FileDownload>
          {/* USER 2026-11-10 m3ef1104c77c6 "the listed files should have the embedded content inline": chat's own card for the
              types chat embeds (image, video, audio; lazy, same size limits); any other type stays this plain row. */}
          {(isImg(file.name) || mediaFormat(file.name) || isInviteFile(file.name, file.bytes, href)) && <div className="agent-file-embed">
            <SentFileCard slug={slug} nid={nid} file={{ name: file.name, path: file.path, bytes: file.bytes, note: file.note }} /></div>}
        </li>
      })}</ol>
    </div>
    {feed.showJump && <button className="jumpbottom" onClick={() => feed.follow()} title="jump to the newest file">↓ jump to bottom</button>}
    </div>
  </section>
}

function uniqueFiles(files: DeliveredFile[]): DeliveredFile[] {
  const seen = new Set<string>()
  return files.filter(file => !seen.has(file.delivery_id) && Boolean(seen.add(file.delivery_id)))
}
