// The player of a voice note, as in Hubchat (its components/VoicePlayer.tsx, kept in step): play, a waveform to seek on
// and the times. The sound itself is the <audio> of its media card (media.tsx), which also says when it can't be played.
import { useLayoutEffect, useRef, useState } from 'react'
import type { RefObject } from 'react'

const voiceTime = (n: number) => Math.floor(n / 60) + ':' + String(Math.floor(n % 60)).padStart(2, '0')

/** A finger resting this long opens the message's menu: it must not also move the sound. */
const HOLD_MS = 450
/** How long after a finger is gone the slider can still move for it. */
const LATE_MS = 700

// Decorative seek track, not a decoded copy of a potentially large file.
const bars = [30, 52, 38, 72, 58, 90, 66, 40, 24, 35, 57, 79, 49, 72, 46, 24, 44, 69,
  94, 66, 45, 57, 32, 26, 42, 74, 54, 82, 70, 49, 28, 37, 61, 41, 28]

let playing: HTMLMediaElement | null = null
/** One voice note sounds at a time. */
export function voiceStarted(media: HTMLMediaElement | null) {
  if (playing !== media) playing?.pause()
  playing = media
}

export function VoicePlayer({ media, onError }: { media: RefObject<HTMLMediaElement | null>; onError: () => void }) {
  const [on, setOn] = useState(false)
  const [elapsed, setElapsed] = useState(0)
  const [length, setLength] = useState(0)
  const play = useRef<HTMLButtonElement>(null)
  // a finger on the track: a tap or a drag seeks, a hold doesn't. The browser moves the slider as soon as it is touched.
  const finger = useRef<{ at: number; x: number; drag: boolean; /** when it was gone */ up: number; held: boolean; to?: number } | null>(null)
  const seek = (t: number) => { if (media.current) media.current.currentTime = t }
  useLayoutEffect(() => {
    const a = media.current
    if (!a) return
    const sync = () => {
      setOn(!a.paused)
      setElapsed(a.currentTime)
      const end = a.seekable?.length ? a.seekable.end(a.seekable.length - 1) : 0
      setLength(Number.isFinite(a.duration) ? a.duration : Number.isFinite(end) ? end : 0)
    }
    const events = ['loadedmetadata', 'durationchange', 'timeupdate', 'progress', 'play', 'pause', 'emptied']
    events.forEach(e => a.addEventListener(e, sync))
    sync()
    return () => events.forEach(e => a.removeEventListener(e, sync))
  }, [media])
  return <div className="voice-player">
    <button ref={play} type="button" className="voice-play" aria-label={on ? 'Pause' : 'Play voice note'}
      onClick={() => {
        const a = media.current
        if (!a) return
        if (a.paused) void a.play().catch((e: Error) => { if (e.name !== 'AbortError' && play.current) onError() })
        else a.pause()
      }}>{on ? 'Ⅱ' : '▶'}</button>
    <div className="voice-track">
      <div className="voice-wave" aria-hidden="true">
        {bars.map((height, i) => <i key={i} style={{ height: height + '%' }}
          className={length && i / bars.length < elapsed / length ? 'played' : undefined} />)}
      </div>
      <input type="range" aria-label="Seek voice note" min="0" max={length} step="0.1" disabled={!length}
        value={Math.min(elapsed, length)}
        onKeyDown={() => { finger.current = null }}
        onPointerDown={e => { finger.current = e.pointerType === 'mouse' ? null : { at: Date.now(), x: e.clientX, drag: false, up: 0, held: false } }}
        onPointerMove={e => { const f = finger.current; if (f && !f.up && Math.abs(e.clientX - f.x) > 8 && Date.now() - f.at < HOLD_MS) f.drag = true }}
        onPointerUp={() => {
          const f = finger.current
          if (!f) return
          f.up = Date.now(); f.held = !f.drag && Date.now() - f.at >= HOLD_MS
          if (!f.drag && !f.held && f.to !== undefined) seek(f.to)
        }}
        onPointerCancel={() => { const f = finger.current; if (f) { f.up = Date.now(); f.held = !f.drag } }}
        onChange={e => {
          const to = Number(e.target.value)
          // later moves are no finger's (a screen reader)
          if (finger.current?.up && Date.now() - finger.current.up > LATE_MS) finger.current = null
          const f = finger.current
          if (!f || f.drag || (f.up && !f.held)) seek(to)
          else if (!f.up) f.to = to
        }} />
      <div className="voice-time"><span>{voiceTime(elapsed)}</span><span>{length ? voiceTime(Math.ceil(length)) : '–:––'}</span></div>
    </div>
  </div>
}
