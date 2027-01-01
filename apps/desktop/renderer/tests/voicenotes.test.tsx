// A voice note shows only its player (USER 2026-12-31 me3c9dead366f; docs/rust-engine/chat-media-cards.md "Voice notes"):
// no card, no file name, the download in the menu. Every other sound or video file keeps its card (mediacards.test.tsx).
import './harness'
import test from 'node:test'
import assert from 'node:assert/strict'
import { inAct, mountView } from './harness'
import { SentFileCard } from '../src/canvas/filecard'
import { ObjectMenuBoundary, useContextMenu } from '../src/canvas/contextmenu'
import { MailAttachments } from '../src/canvas/mail'
import { SegmentAttachments } from '../src/events/segments'
import { filesLine } from '../src/canvas/attachonly'
import type { MailRow } from '../src/types'

const NOTE = 'voice-note-1766484000000.webm'
const media = (t: import('node:test').TestContext, plays = true) => {
  const proto = window.HTMLMediaElement.prototype
  t.mock.method(proto, 'canPlayType', () => plays ? 'probably' : '')
  t.mock.method(proto, 'pause', () => {}); t.mock.method(proto, 'load', () => {})
  return t.mock.method(proto, 'play', () => Promise.resolve())
}
const note = (more: { note?: string } = {}) => <SentFileCard slug="synthetic" nid="agent" file={{ name: NOTE, path: NOTE, bytes: 1200, ...more }} />
const rightClick = (el: Element) => inAct(() => { el.dispatchEvent(new window.MouseEvent('contextmenu', { bubbles: true, cancelable: true })) })
const items = () => [...document.querySelectorAll('.ctxmenu [role="menuitem"]')].map(x => x.textContent)
const wave = (el: Element) => el.querySelector<HTMLInputElement>('[aria-label="Seek voice note"]')!

test('a voice note is its player alone, wherever a file is shown, and WebM is no video', async t => {
  media(t)
  const row = { id: 'm', from: 'a', to: 'user', at: '2026-12-31T10:00:00Z', body: '', attachments: [{ name: NOTE, path: NOTE, bytes: 1200 }] } as unknown as MailRow
  for (const view of [note(), <SegmentAttachments slug="synthetic" nid="agent" values={[{ name: NOTE, path: NOTE, bytes: 1200 }]} />,
    <MailAttachments m={row} fileHref={p => '/api/orgs/synthetic/nodes/agent/file?path=' + p} />]) {
    const v = await mountView(view, el => el)
    assert.ok(v.el.querySelector('.voicenote [aria-label="Play voice note"]') && wave(v.el))
    assert.equal(v.el.querySelectorAll('audio').length, 1)
    assert.equal(v.el.querySelector('audio')!.getAttribute('src'), `/api/orgs/synthetic/nodes/agent/file?path=${NOTE}&media=true`)
    assert.ok(!v.el.querySelector('video, .filecard, a[download]'))
    assert.ok(!v.el.textContent!.includes('voice-note-'))
    await v.unmount()
  }
})

test('how the agent got it, and a delivery\'s own note, stay under the player', async t => {
  media(t)
  const v = await mountView(<><SegmentAttachments slug="synthetic" nid="agent" values={[{ name: NOTE, path: NOTE, given: 'sound' }]} />{note({ note: 'For the intro' })}</>, el => el)
  t.after(() => v.unmount())
  assert.deepEqual([...v.el.querySelectorAll('.voicenote .fc-note')].map(x => x.textContent), ['Given to the agent as sound', 'For the intro'])
})

test('other sound files keep their card', async t => {
  media(t)
  const v = await mountView(<>{['voice-note-mine.webm', 'song.ogg'].map(name => <SentFileCard key={name} slug="synthetic" nid="agent" file={{ name, path: name, bytes: 9 }} />)}</>, el => el)
  t.after(() => v.unmount())
  assert.equal(v.el.querySelectorAll('.mediacard').length, 2)
  assert.equal(v.el.querySelector('.voicenote'), null)
})

test('one that can\'t be played has its card back, with the reason', async t => {
  media(t, false)
  const v = await mountView(note(), el => el)
  assert.ok(v.el.querySelector('.mediacard a[download]') && !v.el.querySelector('.voicenote'))
  assert.match(v.el.textContent!, /not supported here/)
  await v.unmount()
  t.mock.restoreAll(); media(t)
  const w = await mountView(note(), el => el)
  t.after(() => w.unmount())
  await inAct(() => { w.el.querySelector('audio')!.dispatchEvent(new window.Event('error')) })
  assert.ok(w.el.querySelector('.mediacard a[download]') && !w.el.querySelector('.voicenote'))
  assert.match(w.el.textContent!, /Preview unavailable/)
})

function Row() {
  const menu = useContextMenu()
  return <div className="row" onContextMenu={e => { menu.open(e, [{ label: 'Reply', onSelect: () => {} }]) }}>{note()}{menu.node}</div>
}
test('Download comes first in the menu of what it is in, and is there without one', async t => {
  media(t)
  const asked: string[] = [], saved: string[] = []
  t.mock.method(globalThis, 'fetch', async (url: string, init?: RequestInit) => { asked.push(`${init?.method} ${url}`); return new Response(null, { headers: {} }) })
  t.mock.method(window.HTMLAnchorElement.prototype, 'click', function (this: HTMLAnchorElement) { saved.push(this.download) })
  for (const [view, want] of [[<Row />, ['Download', 'Reply']], [<ObjectMenuBoundary>{note()}</ObjectMenuBoundary>, ['Download']]] as const) {
    const v = await mountView(view, el => el)
    // the slider is an input, but nothing in it can be edited: the browser's menu has nothing to offer there
    for (const spot of [wave(v.el), v.el.querySelector('[aria-label="Play voice note"]')!]) {
      await rightClick(spot)
      assert.deepEqual(items(), [...want])
    }
    await inAct(async () => { (document.querySelector('.ctxmenu [role="menuitem"]') as HTMLElement).click(); await new Promise(r => setTimeout(r, 10)) })
    await v.unmount()
  }
  assert.deepEqual(saved, [NOTE, NOTE])
  assert.deepEqual(asked, Array(2).fill(`HEAD /api/orgs/synthetic/nodes/agent/file?path=${NOTE}`))
})

function LateRow() {
  const menu = useContextMenu()
  return <div onContextMenu={e => {
    const id = menu.open(e, [{ label: 'Reply', onSelect: () => {} }])!
    setTimeout(() => menu.replace([{ label: 'Reply', onSelect: () => {} }, { label: 'View', onSelect: () => {} }], id), 5)
    setTimeout(() => menu.append({ label: 'Last', onSelect: () => {} }, id), 10)
  }}>{note()}{menu.node}</div>
}
test('Download stays first when the menu gets other entries later', async t => {
  media(t)
  const v = await mountView(<LateRow />, el => el)
  t.after(() => v.unmount())
  await rightClick(wave(v.el))
  await inAct(() => new Promise<void>(r => setTimeout(r, 40)))
  assert.deepEqual(items(), ['Download', 'Reply', 'View', 'Last'])
})

test('playing one pauses the other', async t => {
  media(t)
  const v = await mountView(<>{note()}{note()}</>, el => el)
  t.after(() => v.unmount())
  const [a, b] = [...v.el.querySelectorAll('audio')]
  const paused: string[] = []
  a!.pause = () => { paused.push('a') }; b!.pause = () => { paused.push('b') }
  await inAct(() => { a!.dispatchEvent(new window.Event('play')) }); paused.length = 0
  await inAct(() => { b!.dispatchEvent(new window.Event('play')) })
  assert.deepEqual(paused, ['a'])
})

test('a finger: a hold leaves the sound where it is, a tap and a drag seek', async t => {
  media(t)
  const v = await mountView(note(), el => el)
  t.after(() => v.unmount())
  const sound = v.el.querySelector('audio')!; let now = 1
  Object.defineProperties(sound, { duration: { value: 10 }, currentTime: { get: () => now, set: (n: number) => { now = n } }, seekable: { value: { length: 0 } } })
  await inAct(() => { sound.dispatchEvent(new window.Event('loadedmetadata')) })
  const fire = (type: string, x: number) => inAct(() => { const e = new window.MouseEvent(type, { bubbles: true, clientX: x, button: 0 }); Object.defineProperty(e, 'pointerType', { value: 'touch' }); wave(v.el).dispatchEvent(e) })
  const slide = (n: string) => inAct(() => { Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value')!.set!.call(wave(v.el), n); wave(v.el).dispatchEvent(new window.Event('input', { bubbles: true })) })
  const wait = (ms: number) => inAct(() => new Promise<void>(r => setTimeout(r, ms)))
  await fire('pointerdown', 50); await slide('5'); await wait(500); await fire('pointerup', 50); await slide('5.1')
  assert.equal(now, 1, 'held')
  await fire('pointerdown', 50); await slide('5'); await fire('pointerup', 50)
  assert.equal(now, 5, 'tapped')
  await fire('pointerdown', 50); await fire('pointermove', 70); await slide('7'); await fire('pointerup', 70)
  assert.equal(now, 7, 'dragged')
  await wait(750); await slide('3')
  assert.equal(now, 3, 'a screen reader seeks without a finger')
})

test('a list row and a quote call it Voice note, any other file by its name', () => {
  assert.equal(filesLine([{ name: NOTE }]), 'Voice note')
  assert.equal(filesLine([{ name: 'song.ogg' }]), 'song.ogg')
  assert.equal(filesLine([{}]), 'a file')
  assert.equal(filesLine([{ name: NOTE }, { name: 'song.ogg' }]), '2 files')
  assert.equal(filesLine([]), '')
})
