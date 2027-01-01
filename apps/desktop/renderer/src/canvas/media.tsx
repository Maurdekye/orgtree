import { useEffect, useRef, useState } from 'react'
import { fmtBytes, MidElide } from './img'
import { DownloadIcon } from '../icons'
import { isVoiceNote } from './voicenote'
import { VoicePlayer, voiceStarted } from './voiceplayer'
import { isDocumentHidden, useSurfaceDocument, watchDocumentHidden } from '../popout'

export const MEDIA_MAX_BYTES = 256 * 1024 * 1024
const formats: Record<string, [kind: 'video' | 'audio', mime: string]> = {
  mp4: ['video', 'video/mp4'], webm: ['video', 'video/webm'],
  mp3: ['audio', 'audio/mpeg'], wav: ['audio', 'audio/wav'], ogg: ['audio', 'audio/ogg'],
  m4a: ['audio', 'audio/mp4'], aac: ['audio', 'audio/aac'], flac: ['audio', 'audio/flac'],
}
/** A voice note recorded as WebM is sound, any other WebM a video. */
export const mediaFormat = (name?: string | null) => isVoiceNote(name) && /\.webm$/i.test(name!) ? ['audio', 'audio/webm'] as [kind: 'video' | 'audio', mime: string] : formats[name?.split('.').at(-1)?.toLowerCase() ?? '']

/** Only the existing authenticated file route, never authored URLs/file://. */
export function mediaHref(href: string): string | null {
  if (!href.startsWith('/api/orgs/')) return null
  const url = new URL(href, 'http://media.invalid')
  if (url.origin !== 'http://media.invalid' || !/^\/api\/orgs\/[^/]+\/nodes\/[^/]+\/file$/.test(url.pathname)
    || !url.searchParams.has('path')) return null
  url.searchParams.set('media', 'true')
  return url.pathname + url.search
}

/** Shared by delivered files and received/sent message attachment cards. */
export function MediaCard(props: { href: string; name: string; bytes?: number | null; note?: string | null }) {
  return <MediaPlayer key={JSON.stringify([props.href, props.name, props.bytes])} {...props} />
}

const NOT_SUPPORTED = 'This format is not supported here. Download the file to open it in another app.'

/** A video opens on render (USER 2026-10-30 m478dfd75cf44 "inline videos should open automatically, just not play until
 *  clicked"): its player and first frame show while the card is on screen, loaded with `preload="metadata"`; only its own
 *  controls play it. Scrolled away, hidden or unmounted, it is released, and it comes back paused. AUDIO IS THE SAME (USER
 *  2026-11-10 m3ef1104c77c6 "audio downloads should have the audio player already visible, there shouldnt be a button to press
 *  to reveal it. it should work like video downloads"; replaces the 4.5.0 "Play audio" button): same element rules, same
 *  preload, same release, no autoplay. A VOICE NOTE is its player alone (USER 2026-12-31 me3c9dead366f), without the card,
 *  the name and the size; its Download is in the menu (voicenote.ts). The card is back when it can't be played. */
function MediaPlayer({ href, name, bytes, note }: { href: string; name: string; bytes?: number | null; note?: string | null }) {
  const surfaceDoc = useSurfaceDocument()
  const [error, setError] = useState('')
  const [onScreen, setOnScreen] = useState(() => typeof IntersectionObserver === 'undefined' && !isDocumentHidden(surfaceDoc))
  const element = useRef<HTMLMediaElement | null>(null), card = useRef<HTMLDivElement>(null)
  const version = useRef(0)
  const format = mediaFormat(name), src = mediaHref(href)
  const tooBig = bytes != null && bytes > MEDIA_MAX_BYTES
  const kind = format?.[0] ?? 'video'
  const voice = isVoiceNote(name) && !tooBig && !!src && !error
  const release = (media = element.current) => {
    version.current++
    if (media?.hasAttribute('src')) { media.pause(); media.removeAttribute('src'); media.load() }
  }
  useEffect(() => {
    const mountedMedia = element.current
    const ownerDoc = card.current?.ownerDocument ?? mountedMedia?.ownerDocument ?? surfaceDoc
    const Observer = ownerDoc.defaultView?.IntersectionObserver ?? (typeof IntersectionObserver !== 'undefined' ? IntersectionObserver : undefined)
    let inView = !Observer
    const settle = () => {
      // ⚠ A VIDEO THAT HAS TAKEN THE WHOLE SCREEN IS ON SCREEN, whatever its card reports (USER 2026-10-30
      // md731a537e304 "i cant maximize inline videos"): releasing it here would blank the fullscreen player.
      // Leaving fullscreen settles again, so a card that is then out of view still lets go.
      if (mountedMedia && ownerDoc.fullscreenElement === mountedMedia) return
      const on = inView && !isDocumentHidden(ownerDoc)
      setOnScreen(on)
      if (!on) release(mountedMedia)
    }
    const observer = !Observer ? null : new Observer(entries => {
      const latest = entries.at(-1)
      if (latest) { inView = latest.isIntersecting; settle() }
    })
    if (card.current) observer?.observe(card.current)
    const stopVisibility = watchDocumentHidden(ownerDoc, settle)
    ownerDoc.addEventListener('fullscreenchange', settle)
    settle()
    return () => {
      observer?.disconnect()
      stopVisibility()
      ownerDoc.removeEventListener('fullscreenchange', settle)
    }
  }, [surfaceDoc])
  // a player asks for its metadata (and a video its first frame) while its card is on screen, and lets go when it is not
  useEffect(() => {
    const media = element.current
    if (!onScreen || !media || !format || !src || tooBig) return
    if (!media.canPlayType(format[1])) { setError(NOT_SUPPORTED); return }
    setError('')
    media.src = src
    return () => release(media)
  }, [onScreen, surfaceDoc])
  const fail = () => { release(); setError('Preview unavailable. Download the file to open it in another app.') }
  return <div ref={card} className={voice ? 'voicenote' : `filecard mediacard ${kind}card`}
    data-voice-href={voice ? href : undefined} data-voice-name={voice ? name : undefined}
    onClick={event => event.stopPropagation()} onKeyDown={event => event.stopPropagation()}
    onPointerDown={event => { if (event.button === 0) event.stopPropagation() }}>
    {!tooBig && src && format ? <>
      {kind === 'video' ? <video ref={node => { element.current = node }} controls preload="metadata" playsInline hidden={!!error} aria-label={name} onError={fail} />
        : <audio ref={node => { element.current = node }} controls={!voice} preload="metadata" hidden={voice || !!error} aria-label={name} onError={fail}
          onPlay={isVoiceNote(name) ? e => voiceStarted(e.currentTarget) : undefined} />}
    </> : null}
    {voice ? <><VoicePlayer media={element} onError={fail} />{note && <span className="fc-note">{note}</span>}</> : <span className="fc-body"><span className="fc-row"><span className="fc-name" title={name}><MidElide name={name} /></span>
      <span className="dim"> · {fmtBytes(bytes)}</span>
      <a className="fdl" href={href} download={name} title="Download"><DownloadIcon fontSize="inherit" /></a></span>
      {note && <span className="fc-note">{note}</span>}
      {(error || tooBig) && <span className="fc-note" role="status">{tooBig ? 'Playback is limited to 256 MiB. Download this file to open it.' : error}</span>}
    </span>}
  </div>
}
