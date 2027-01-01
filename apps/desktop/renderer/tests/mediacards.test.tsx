import './harness'
import test from 'node:test'
import assert from 'node:assert/strict'
import { flush, inAct, mountView } from './harness'
import { MovableSurface, PopoutButton } from '../src/popout'
import { SentFileCard } from '../src/canvas/filecard'
import { MediaCard, MEDIA_MAX_BYTES, mediaHref } from '../src/canvas/media'
import { MailReadPane } from '../src/canvas/mail'
import { navigationBlocked } from '../src/shell/navigationkeys'
import { SegmentAttachments } from '../src/events/segments'

const href = '/api/orgs/synthetic/nodes/agent/file?path=clip.webm'
function mediaMocks(t: import('node:test').TestContext) {
  const proto = window.HTMLMediaElement.prototype
  t.mock.method(proto, 'canPlayType', () => 'probably')
  const play = t.mock.method(proto, 'play', () => Promise.resolve())
  const pause = t.mock.method(proto, 'pause', () => {})
  t.mock.method(proto, 'load', () => {})
  return { play, pause }
}

// USER 2026-10-30 m478dfd75cf44 "inline videos should open automatically, just not play until clicked": a video card shows
// its player and first frame when it renders. Only the metadata is asked for, nothing plays, and the player's own
// controls start it. (This replaces the 4.5.0 "Media loads only after Play" for video; audio followed on 2026-11-10, below.)
test('a video card opens its player on render and does not play until its own control is used', async t => {
  const m = mediaMocks(t)
  const v = await mountView(<SentFileCard slug="synthetic" nid="agent" file={{name:'clip.webm',path:'clip.webm',bytes:1200}} />, el => el)
  t.after(() => v.unmount())
  const video = v.el.querySelector('video')!
  assert.equal(video.hidden, false, 'the player is shown on render')
  assert.equal(video.controls, true, 'with its native controls, which are the Play')
  assert.equal(video.getAttribute('preload'), 'metadata', 'only the metadata and first frame are asked for')
  assert.equal(video.getAttribute('src'), href + '&media=true', 'the authorized route, set on render')
  assert.equal(video.autoplay, false)
  assert.equal(m.play.mock.callCount(), 0, 'nothing plays by itself')
  assert.equal(v.el.querySelector('.media-play'), null, 'no separate Play button: the player is already open')
})

// USER 2026-11-10 m3ef1104c77c6 "audio downloads should have the audio player already visible, there shouldnt be a button to press
// to reveal it. it should work like video downloads": an audio card is a video card with a different element.
test('an audio card shows its player on render, like a video card, with no button to reveal it', async t => {
  const m = mediaMocks(t)
  const v = await mountView(<SentFileCard slug="synthetic" nid="agent" file={{name:'sound.wav',path:'sound.wav',bytes:1200}} />, el => el)
  t.after(() => v.unmount())
  const audio = v.el.querySelector('audio')!
  assert.equal(audio.hidden, false, 'the player is shown on render')
  assert.equal(audio.controls, true, 'with its native controls, which are the Play')
  assert.equal(audio.getAttribute('preload'), 'metadata', 'the same preload as video')
  assert.equal(audio.getAttribute('src'), href.replace('clip.webm', 'sound.wav') + '&media=true', 'the authorized route, set on render')
  assert.equal(audio.autoplay, false)
  assert.equal(m.play.mock.callCount(), 0, 'nothing plays by itself')
  assert.equal(v.el.querySelector('.media-play'), null, 'no Play audio button')
  assert.equal(v.el.querySelector('button'), null)
})

test('media cards retain existing image, caption and ordinary download behavior', async t => {
  const v = await mountView(<><SentFileCard slug="synthetic" nid="agent" file={{name:'picture.png',path:'picture.png',bytes:10,note:'An image'}} />
    <SentFileCard slug="synthetic" nid="agent" file={{name:'archive.zip',path:'archive.zip',bytes:12}} /></>, el => el)
  t.after(() => v.unmount())
  assert.equal(v.el.querySelectorAll('img').length, 1)
  assert.ok(v.el.textContent?.includes('An image'))
  assert.equal(v.el.querySelectorAll('a[download]').length, 2)
  assert.equal(v.el.querySelector('audio,video'), null)
})

test('an audio card releases its source when it unmounts, and its own control owns the keyboard', async t => {
  const m = mediaMocks(t)
  const v = await mountView(<MediaCard href={href.replace('clip.webm', 'sound.wav')} name="sound.wav" bytes={10} />, el => el)
  const media = v.el.querySelector('audio')!
  assert.equal(media.getAttribute('src'), href.replace('clip.webm', 'sound.wav') + '&media=true')
  assert.equal(media.autoplay, false)
  assert.equal(m.play.mock.callCount(), 0)
  const key = new KeyboardEvent('keydown', {key:' '})
  Object.defineProperty(key, 'target', {value:media})
  assert.equal(navigationBlocked(key, document), true, 'native controls own keyboard navigation')
  await v.unmount()
  assert.equal(media.hasAttribute('src'), false, 'captured media element is released after its ref detaches')
  assert.ok(m.pause.mock.callCount() > 0)
})

test('a video card releases its source when it unmounts, and its own control owns the keyboard', async t => {
  const m = mediaMocks(t)
  const v = await mountView(<MediaCard href={href} name="clip.webm" bytes={10} />, el => el)
  const media = v.el.querySelector('video')!
  assert.equal(media.getAttribute('src'), href + '&media=true')
  const key = new KeyboardEvent('keydown', {key:' '})
  Object.defineProperty(key, 'target', {value:media})
  assert.equal(navigationBlocked(key, document), true, 'native controls own keyboard navigation')
  await v.unmount()
  assert.equal(media.hasAttribute('src'), false, 'captured media element is released after its ref detaches')
  assert.ok(m.pause.mock.callCount() > 0)
})

function observerMock(t: import('node:test').TestContext) {
  let notify: IntersectionObserverCallback = () => {}
  const before = Object.getOwnPropertyDescriptor(globalThis, 'IntersectionObserver')
  class Observer { constructor(cb: IntersectionObserverCallback) { notify = cb } observe() {} disconnect() {} }
  Object.defineProperty(globalThis, 'IntersectionObserver', { configurable: true, value: Observer })
  t.after(() => before ? Object.defineProperty(globalThis, 'IntersectionObserver', before) : delete (globalThis as { IntersectionObserver?: unknown }).IntersectionObserver)
  return (isIntersecting: boolean) => inAct(() => notify([{ isIntersecting } as IntersectionObserverEntry], {} as IntersectionObserver))
}

test('an audio card loads only while it is on screen, comes back paused, and a new file replaces the old player', async t => {
  const m = mediaMocks(t)
  const sound = href.replace('clip.webm', 'sound.wav')
  const intersect = observerMock(t)
  const v = await mountView(<MediaCard href={sound} name="sound.wav" />, el => el)
  t.after(() => v.unmount())
  const audio = v.el.querySelector('audio')!
  assert.equal(audio.hasAttribute('src'), false, 'nothing is requested before the card is seen')
  await intersect(true)
  assert.equal(audio.getAttribute('src'), sound + '&media=true', 'seen: the player opens')
  await intersect(false)
  assert.equal(audio.hasAttribute('src'), false, 'scrolled away: the source is released')
  assert.ok(m.pause.mock.callCount() > 0)
  await intersect(true)
  assert.equal(audio.getAttribute('src'), sound + '&media=true', 'back in view: the player opens again')
  assert.equal(m.play.mock.callCount(), 0, 'and it never resumes by itself')
  await v.render(<MediaCard href={sound.replace('synthetic', 'other-org')} name="sound.wav" />)
  assert.equal(audio.hasAttribute('src'), false, 'a new file replaces the old player')
})

test('a video card loads only while it is on screen, and coming back reopens it paused', async t => {
  const m = mediaMocks(t)
  const intersect = observerMock(t)
  const v = await mountView(<MediaCard href={href} name="clip.webm" />, el => el)
  t.after(() => v.unmount())
  const video = v.el.querySelector('video')!
  assert.equal(video.hasAttribute('src'), false, 'nothing is requested before the card is seen')
  await intersect(true)
  assert.equal(video.getAttribute('src'), href + '&media=true', 'seen: the player opens')
  await intersect(false)
  assert.equal(video.hasAttribute('src'), false, 'scrolled away: the source is released')
  assert.ok(m.pause.mock.callCount() > 0)
  await intersect(true)
  assert.equal(video.getAttribute('src'), href + '&media=true', 'back in view: the player opens again')
  assert.equal(m.play.mock.callCount(), 0, 'and it never resumes by itself')
  await v.render(<MediaCard href={href.replace('synthetic', 'other-org')} name="clip.webm" />)
  assert.equal(video.hasAttribute('src'), false, 'a new file replaces the old player')
})

// USER 2026-10-30 md731a537e304 "issue, i cant maximize inline videos". Whatever the observer says about the card while its
// video takes the whole screen, that must not tear the video down.
test('a video that has taken the whole screen keeps its source when its card is reported offscreen', async t => {
  mediaMocks(t)
  const intersect = observerMock(t)
  const v = await mountView(<MediaCard href={href} name="clip.webm" />, el => el)
  t.after(() => v.unmount())
  await intersect(true)
  const video = v.el.querySelector('video')!
  Object.defineProperty(document, 'fullscreenElement', { configurable: true, value: video })
  t.after(() => { delete (document as { fullscreenElement?: unknown }).fullscreenElement })
  await intersect(false)
  assert.equal(video.getAttribute('src'), href + '&media=true', 'fullscreen is not offscreen')
  assert.equal(video.hidden, false)
  Object.defineProperty(document, 'fullscreenElement', { configurable: true, value: null })
  await intersect(false)
  assert.equal(video.hasAttribute('src'), false, 'out of fullscreen and offscreen: released as before')
})

test('media cards retain Download on size, codec, decode and unsafe URL failures', async t => {
  mediaMocks(t)
  const v = await mountView(<MediaCard href={href} name="large.webm" bytes={MEDIA_MAX_BYTES+1} />, el => el)
  t.after(() => v.unmount())
  assert.equal(v.el.querySelector('button'), null)
  assert.ok(v.el.textContent?.includes('256 MiB'))
  await v.render(<MediaCard href={href} name="clip.webm" bytes={MEDIA_MAX_BYTES} />)
  await inAct(() => v.el.querySelector('video')!.dispatchEvent(new Event('error')))
  assert.ok(v.el.textContent?.includes('Preview unavailable'))
  assert.ok(v.el.querySelector('a[download]'))
  assert.equal(v.el.querySelector('video')!.hidden, true, 'a video that cannot be opened is not left as an empty player')
  t.mock.method(window.HTMLMediaElement.prototype, 'canPlayType', () => '')
  await v.render(<MediaCard href={href} name="other.webm" bytes={MEDIA_MAX_BYTES} />)
  assert.ok(v.el.textContent?.includes('not supported'), 'an unsupported video says so on render')
  assert.equal(v.el.querySelector('video')!.hasAttribute('src'), false)
  await v.render(<MediaCard href={href.replace('clip.webm', 'sound.wav')} name="sound.wav" bytes={MEDIA_MAX_BYTES} />)
  assert.ok(v.el.textContent?.includes('not supported'), 'an unsupported audio file says so on render, like video')
  assert.equal(v.el.querySelector('audio')!.hasAttribute('src'), false)
  for (const bad of ['file:///C:/secret.mp4','https://remote.invalid/video.mp4','//remote.invalid/video.mp4','/api/markdown-image?path=x']) assert.equal(mediaHref(bad), null)
})

test('message attachments share video and audio cards without adding a composer player', async t => {
  mediaMocks(t)
  const v = await mountView(<MailReadPane cur={{id:'synthetic-mail',from:'agent',kind:'message',body:'Media',at:'2026-10-25T00:00:00Z',attachments:[{name:'clip.webm',path:'clip.webm',bytes:10},{name:'sound.wav',path:'sound.wav',bytes:10},{name:'missing.mp4'}]}}
    members={[]} sender={id => id} party="agent" fileHref={p => '/api/orgs/synthetic/nodes/agent/file?path='+encodeURIComponent(p)} />, el => el)
  t.after(() => v.unmount())
  assert.equal(v.el.querySelectorAll('.mediacard').length, 2)
  assert.equal(v.el.querySelectorAll('video,audio').length, 2)
  assert.equal(v.el.querySelectorAll('video[src]').length, 1, 'the video opens on render')
  assert.equal(v.el.querySelectorAll('audio[src]').length, 1, 'the audio opens on render like the video')
  assert.ok(v.el.textContent?.includes('missing.mp4'))
})

test('transcript segment attachments cover every approved container and preserve missing/image/download rows', async t => {
  mediaMocks(t)
  const names = ['clip.mp4','clip.webm','sound.mp3','sound.wav','sound.ogg','sound.m4a','sound.aac','sound.flac','image.png','archive.zip']
  const v = await mountView(<SegmentAttachments slug="synthetic" nid="agent" values={[...names.map(name => ({name,path:name,bytes:20})),{name:'missing.mp4'}]} />, el => el)
  t.after(() => v.unmount())
  assert.equal(v.el.querySelectorAll('.mediacard').length, 8)
  assert.equal(v.el.querySelectorAll('video').length, 2)
  assert.equal(v.el.querySelectorAll('audio').length, 6)
  assert.equal(v.el.querySelectorAll('video[src]').length, 2, 'both videos open on render')
  assert.equal(v.el.querySelectorAll('audio[src]').length, 6, 'every audio opens on render too')
  assert.equal(v.el.querySelectorAll('img').length, 1)
  assert.ok(v.el.querySelector('a[download="archive.zip"]'))
  assert.ok(v.el.textContent?.includes('missing.mp4'))
})

test('a recording in the transcript says how the agent was given it', async t => {
  mediaMocks(t)
  const row = (name: string, given?: string) => ({ name, path: name, bytes: 20, given })
  const v = await mountView(<SegmentAttachments slug="synthetic" nid="agent" values={[row('a.m4a', 'sound'), row('b.m4a', 'file'), row('c.m4a')]} />, el => el)
  t.after(() => v.unmount())
  assert.deepEqual([...v.el.querySelectorAll('.mediacard')].map(c => c.querySelector('.fc-note')?.textContent ?? ''),
    ['Given to the agent as sound', 'Given to the agent as a file, not as sound', ''])
})

test('popped-out voice notes and inline videos follow their own window visibility, not the main window', async t => {
  const m = mediaMocks(t)
  const realOpen = window.open, host = window as Window & { orgtreeDesktop?: unknown }, realBridge = host.orgtreeDesktop
  const g = globalThis as Record<string, unknown>, realMut = g.MutationObserver
  const docProto = window.Document.prototype
  const realHidden = Object.getOwnPropertyDescriptor(docProto, 'hidden')
  const realVis = Object.getOwnPropertyDescriptor(docProto, 'visibilityState')
  g.MutationObserver = (window as unknown as Record<string, unknown>).MutationObserver
  const opened: { name: string; child: { document: Document; closed: boolean; close(): void } }[] = []
  const hiddenByDoc = new WeakMap<Document, boolean>()
  Object.defineProperty(docProto, 'hidden', { configurable: true, get() { return hiddenByDoc.get(this) ?? false } })
  Object.defineProperty(docProto, 'visibilityState', { configurable: true, get() { return (hiddenByDoc.get(this) ?? false) ? 'hidden' : 'visible' } })
  const setDocHidden = async (doc: Document, value: boolean) => {
    hiddenByDoc.set(doc, value)
    await inAct(async () => { doc.dispatchEvent(new window.Event('visibilitychange')); await flush() })
  }
  window.open = ((_url?: string | URL, name?: string) => {
    const doc = document.implementation.createHTMLDocument('popout'), noop = () => {}
    const child = { document: doc, closed: false, screenX: 200, screenY: 120, outerWidth: 600, outerHeight: 500,
      MutationObserver: window.MutationObserver,
      focus: noop, close() { child.closed = true }, addEventListener: noop, removeEventListener: noop,
      requestAnimationFrame: (cb: (at: number) => void) => setTimeout(() => cb(0), 0) as unknown as number,
      cancelAnimationFrame: (id: number) => clearTimeout(id) }
    Object.defineProperty(doc, 'defaultView', { value: child, configurable: true })
    opened.push({ name: String(name ?? ''), child })
    return child as unknown as Window
  }) as typeof window.open
  const listeners = new Set<(event: { type: string; data: unknown }) => void>()
  host.orgtreeDesktop = {
    onEvent: (fn: (event: { type: string; data: unknown }) => void) => { listeners.add(fn); return () => { listeners.delete(fn) } },
    getWindowControlsState: () => Promise.resolve({ visible: true, restoreWindows: false, minimized: false, maximized: false }),
    focusPopout: () => Promise.resolve(),
  }
  t.after(() => {
    window.open = realOpen
    if (realBridge === undefined) delete host.orgtreeDesktop; else host.orgtreeDesktop = realBridge
    if (realMut === undefined) delete g.MutationObserver; else g.MutationObserver = realMut
    if (realHidden) Object.defineProperty(docProto, 'hidden', realHidden)
    if (realVis) Object.defineProperty(docProto, 'visibilityState', realVis)
  })
  const emit = (type: string, data: Record<string, unknown>) =>
    inAct(async () => { for (const fn of [...listeners]) fn({ type, data }); for (let i = 0; i < 4; i++) await flush() })
  const voiceHref = '/api/orgs/synthetic/nodes/agent/file?path=voice-note-1766484000000.webm'
  const v = await mountView(<>
    <div id="main-host">
      <MediaCard href={voiceHref} name="voice-note-1766484000000.webm" bytes={1200} />
      <MediaCard href={href} name="clip.webm" bytes={1200} />
    </div>
    <MovableSurface kind="desk:agent" org="synthetic" title="agent">
      <PopoutButton />
      <MediaCard href={voiceHref} name="voice-note-1766484000000.webm" bytes={1200} />
      <MediaCard href={href} name="clip.webm" bytes={1200} />
    </MovableSurface>
  </>, el => el)
  t.after(() => v.unmount())
  await inAct(async () => { for (let i = 0; i < 4; i++) await flush() })
  await inAct(async () => { (v.el.querySelector('.popout-button') as HTMLElement).click(); for (let i = 0; i < 5; i++) await flush() })
  assert.equal(opened.length, 1)
  const { name, child } = opened[0]!
  await emit('popout-state', { name, present: true, maximized: false, visible: true, minimized: false })
  const mainAudio = v.el.querySelector('#main-host audio')!
  const mainVideo = v.el.querySelector('#main-host video')!
  const popAudio = child.document.querySelector('audio')!
  const popVideo = child.document.querySelector('video')!
  assert.ok(popAudio && popVideo, `expected popout media (error=${v.el.textContent?.slice(0, 120)})`)
  assert.equal(popAudio.getAttribute('src'), voiceHref + '&media=true')
  assert.equal(popVideo.getAttribute('src'), href + '&media=true')

  // Main window minimized/hidden: main media releases, popped-out media keeps its source
  // (even if Chromium reports the adopted about:blank document as hidden while native says visible)
  await setDocHidden(child.document, true)
  await setDocHidden(document, true)
  await emit('window-state', { visible: false, minimized: true, maximized: false, restoreWindows: false })
  assert.equal(mainAudio.hasAttribute('src'), false, 'main window audio releases when main hides')
  assert.equal(mainVideo.hasAttribute('src'), false, 'main window video releases when main hides')
  assert.equal(popAudio.getAttribute('src'), voiceHref + '&media=true', 'popped-out voice note stays loaded when main minimizes')
  assert.equal(popVideo.getAttribute('src'), href + '&media=true', 'popped-out video stays loaded when main minimizes')

  // Popped-out window minimized: releases media even when Chromium leaves child.document.hidden === false
  await setDocHidden(child.document, false)
  await emit('popout-state', { name, present: true, maximized: false, visible: false, minimized: true })
  assert.equal(popAudio.hasAttribute('src'), false, 'minimized popped-out voice note releases its source')
  assert.equal(popVideo.hasAttribute('src'), false, 'minimized popped-out video releases its source')
  assert.ok(m.pause.mock.callCount() > 0)

  // Popped-out window restored: media reloads paused; main window restored: main media reloads paused
  await emit('popout-state', { name, present: true, maximized: false, visible: true, minimized: false })
  assert.equal(popAudio.getAttribute('src'), voiceHref + '&media=true', 'restored popout voice note reloads')
  assert.equal(popVideo.getAttribute('src'), href + '&media=true', 'restored popout video reloads')
  assert.equal(m.play.mock.callCount(), 0, 'nothing autoplays on restore')
  await setDocHidden(document, false)
  await emit('window-state', { visible: true, minimized: false, maximized: false, restoreWindows: false })
  assert.equal(mainAudio.getAttribute('src'), voiceHref + '&media=true', 'restored main audio reloads')
  assert.equal(mainVideo.getAttribute('src'), href + '&media=true', 'restored main video reloads')
})

test('without native popout visibility reports, popped-out media falls back to its own document.hidden', async t => {
  mediaMocks(t)
  const realOpen = window.open, g = globalThis as Record<string, unknown>, realMut = g.MutationObserver
  const docProto = window.Document.prototype
  const realHidden = Object.getOwnPropertyDescriptor(docProto, 'hidden')
  const realVis = Object.getOwnPropertyDescriptor(docProto, 'visibilityState')
  g.MutationObserver = (window as unknown as Record<string, unknown>).MutationObserver
  const hiddenByDoc = new WeakMap<Document, boolean>()
  Object.defineProperty(docProto, 'hidden', { configurable: true, get() { return hiddenByDoc.get(this) ?? false } })
  Object.defineProperty(docProto, 'visibilityState', { configurable: true, get() { return (hiddenByDoc.get(this) ?? false) ? 'hidden' : 'visible' } })
  const setDocHidden = async (doc: Document, value: boolean) => {
    hiddenByDoc.set(doc, value)
    await inAct(async () => { doc.dispatchEvent(new window.Event('visibilitychange')); await flush() })
  }
  let childDoc!: Document
  window.open = (() => {
    const doc = document.implementation.createHTMLDocument('popout'), noop = () => {}
    childDoc = doc
    const child = { document: doc, closed: false, screenX: 200, screenY: 120, outerWidth: 600, outerHeight: 500,
      MutationObserver: window.MutationObserver, focus: noop, close() { child.closed = true },
      addEventListener: noop, removeEventListener: noop,
      requestAnimationFrame: (cb: (at: number) => void) => setTimeout(() => cb(0), 0) as unknown as number,
      cancelAnimationFrame: (id: number) => clearTimeout(id) }
    Object.defineProperty(doc, 'defaultView', { value: child, configurable: true })
    return child as unknown as Window
  }) as typeof window.open
  t.after(() => {
    window.open = realOpen
    if (realMut === undefined) delete g.MutationObserver; else g.MutationObserver = realMut
    if (realHidden) Object.defineProperty(docProto, 'hidden', realHidden)
    if (realVis) Object.defineProperty(docProto, 'visibilityState', realVis)
  })
  const voiceHref = '/api/orgs/synthetic/nodes/agent/file?path=voice-note-1766484000000.webm'
  const v = await mountView(<MovableSurface kind="desk:plain" org="synthetic" title="plain">
    <PopoutButton />
    <MediaCard href={voiceHref} name="voice-note-1766484000000.webm" bytes={1200} />
  </MovableSurface>, el => el)
  t.after(() => v.unmount())
  await inAct(async () => { for (let i = 0; i < 4; i++) await flush() })
  await inAct(async () => { (v.el.querySelector('.popout-button') as HTMLElement).click(); for (let i = 0; i < 5; i++) await flush() })
  const popAudio = childDoc.querySelector('audio')!
  assert.equal(popAudio.getAttribute('src'), voiceHref + '&media=true')
  await setDocHidden(document, true)
  assert.equal(popAudio.getAttribute('src'), voiceHref + '&media=true', 'hiding main document does not release popout audio')
  await setDocHidden(childDoc, true)
  assert.equal(popAudio.hasAttribute('src'), false, 'hiding the popout document releases its audio')
  await setDocHidden(childDoc, false)
  assert.equal(popAudio.getAttribute('src'), voiceHref + '&media=true', 'showing the popout document reloads it')
})
