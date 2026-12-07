// The chats panel's message box takes sketches (docs/sketches.md; docket orgtree-chats-panel-sketch-paperclip-fold-out-sk):
// its paperclip folds out "Attach files" and "New Sketch", a picture attached in it has the pencil, the host is handed the
// opener for its conversation's pictures, and every other message box keeps its plain paperclip. Drawing itself is
// proved in a real window (tests/sketch-visual.mjs, Session 0): jsdom has no canvas.
//
// Run:  node apps/desktop/renderer/tests/run.mjs sketchcomposer

import './harness'
import { flush, inAct, mountView } from './harness'
import test from 'node:test'
import type { TestContext } from 'node:test'
import assert from 'node:assert/strict'
import React from 'react'
import { MailReplyBox } from '../src/canvas/mail'
import type { SketchOpener } from '../src/canvas/sketch'
import { resetComposerDrafts } from '../src/composerdrafts'

const W = window as unknown as Window & typeof globalThis
const noop = () => {}
const response = (data: unknown, status = 200) =>
  new Response(JSON.stringify(data), { status, headers: { 'Content-Type': 'application/json' } })

/** uploads answer with a path under uploads/; nothing else is reached */
function fakeEngine(t: TestContext) {
  const uploads: string[] = []
  const saved = globalThis.fetch
  globalThis.fetch = (async (input: RequestInfo | URL) => {
    const url = String(typeof input === 'string' ? input : (input as Request).url)
    if (url.includes('/upload')) {
      const name = new URL(url, 'http://x').searchParams.get('name') ?? 'file'
      uploads.push(name)
      return response({ path: 'uploads/' + name, bytes: 10 })
    }
    return response({})
  }) as typeof fetch
  // jsdom has no canvas: the sheet's page draws nothing here, and says nothing about it
  const getContext = W.HTMLCanvasElement.prototype.getContext
  W.HTMLCanvasElement.prototype.getContext = (() => null) as unknown as typeof getContext
  t.after(() => { globalThis.fetch = saved; W.HTMLCanvasElement.prototype.getContext = getContext })
  return uploads
}

async function mount(t: TestContext, sketch?: React.MutableRefObject<SketchOpener | null>) {
  resetComposerDrafts()
  const view = await mountView(
    <MailReplyBox target="alpha" slug="mine" onSend={noop} toast={noop} quietSent escapeRemovesFile sketch={sketch} />,
    (h) => h)
  let gone = false
  const unmount = async () => { if (!gone) { gone = true; await view.unmount() } }
  t.after(unmount)
  await flush()
  return { el: view.el, unmount }
}
const clip = (root: HTMLElement) => root.querySelector<HTMLButtonElement>('button.cc-attach')!
const menuLabels = () => [...W.document.querySelectorAll('[role="menuitem"]')].map(b => b.textContent?.trim())
async function attachFile(root: HTMLElement, file: File) {
  const input = root.querySelector('input[type=file]') as HTMLInputElement
  Object.defineProperty(input, 'files', { value: [file], configurable: true })
  await inAct(() => { input.dispatchEvent(new W.Event('change', { bubbles: true })) })
  await flush(); await flush()
}

test('the chats paperclip folds out Attach files and Sketch; Sketch opens a blank sheet with Attach', async (t) => {
  fakeEngine(t)
  const ref: React.MutableRefObject<SketchOpener | null> = { current: null }
  const view = await mount(t, ref)
  assert.equal(clip(view.el).getAttribute('aria-haspopup'), 'menu')
  await inAct(() => { clip(view.el).click() })
  assert.deepEqual(menuLabels(), ['Attach files', 'New Sketch'])
  const sketch = [...W.document.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')].find(b => b.textContent?.trim() === 'New Sketch')!
  await inAct(() => { sketch.click() })
  await flush()
  const dialog = W.document.querySelector('[role="dialog"].sk-modal')
  assert.ok(dialog, 'the sketch sheet is open')
  assert.equal(dialog.getAttribute('aria-label'), 'Sketch')
  const labels = [...dialog.querySelectorAll('button')].map(b => b.getAttribute('aria-label') ?? b.textContent?.trim())
  for (const want of ['Pen', 'Line', 'Arrow', 'Box', 'Text', 'Pin', 'Pan and crop', 'Undo', 'Redo', 'Clear', 'Cancel', 'Attach'])
    assert.ok(labels.includes(want), `the sheet has ${want}: ${labels.join(', ')}`)
  // Escape is the sheet's: an untouched page closes at once
  await inAct(() => { W.dispatchEvent(new W.KeyboardEvent('keydown', { key: 'Escape', bubbles: true })) })
  await flush()
  assert.equal(W.document.querySelector('.sk-modal'), null, 'Escape closed the sheet')
})

test('pen, line, arrow and box offer colour and width; text colour and Text size; pin colour only; Pan and crop neither', async (t) => {
  fakeEngine(t)
  const view = await mount(t, { current: null })
  await inAct(() => { clip(view.el).click() })
  await inAct(() => { [...W.document.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')].find(b => b.textContent?.trim() === 'New Sketch')!.click() })
  await flush()
  // a click, then a read once React has drawn the tool's options
  const options = async (tool: string) => {
    await inAct(() => { W.document.querySelector<HTMLButtonElement>(`.sk-tool[aria-label="${tool}"]`)!.click() })
    const right = [...W.document.querySelectorAll('.sk-right button')].map(b => b.getAttribute('aria-label'))
    return { colour: right.includes('Red'), width: right.includes('Thick'), size: right.includes('Large'), clear: right.includes('Clear') }
  }
  for (const tool of ['Pen', 'Line', 'Arrow', 'Box']) assert.deepEqual(await options(tool), { colour: true, width: true, size: false, clear: true }, tool)
  assert.deepEqual(await options('Text'), { colour: true, width: false, size: true, clear: true }, 'Text')
  // Text size (user 2026-12-07 m8a299d2ba642): four sizes, Medium chosen; a press chooses another
  const sizes = () => [...W.document.querySelectorAll<HTMLButtonElement>('.sk-size')].map(b => [b.getAttribute('aria-label'), b.getAttribute('aria-pressed')])
  assert.deepEqual(sizes(), [['Small', 'false'], ['Medium', 'true'], ['Large', 'false'], ['Extra large', 'false']])
  assert.equal(W.document.querySelector('.sk-right [role="group"]')?.getAttribute('aria-label'), 'Text size')
  await inAct(() => { W.document.querySelector<HTMLButtonElement>('.sk-size[aria-label="Large"]')!.click() })
  assert.deepEqual(sizes().filter(([, p]) => p === 'true').map(([l]) => l), ['Large'])
  assert.deepEqual(await options('Pin'), { colour: true, width: false, size: false, clear: true }, 'Pin')
  const crop = await options('Pan and crop')
  assert.deepEqual(crop, { colour: false, width: false, size: false, clear: true })
})

test('a picture attached in the chats box has the pencil (Sketch on it); a file that is no picture has none', async (t) => {
  const uploads = fakeEngine(t)
  const view = await mount(t, { current: null })
  await attachFile(view.el, new W.File(['x'], 'shot.png', { type: 'image/png' }))
  await attachFile(view.el, new W.File(['x'], 'notes.txt', { type: 'text/plain' }))
  assert.deepEqual(uploads, ['shot.png', 'notes.txt'])
  const pencils = [...view.el.querySelectorAll<HTMLButtonElement>('.attach-row .att-edit')]
  assert.equal(pencils.length, 1, 'one pencil, on the picture')
  assert.equal(pencils[0]!.getAttribute('aria-label'), 'Sketch on it')
  assert.ok(pencils[0]!.closest('.attach-thumbwrap'), 'on the picture card')
})

test('the host is handed the opener while the box is there, and no other message box changes', async (t) => {
  fakeEngine(t)
  const ref: React.MutableRefObject<SketchOpener | null> = { current: null }
  const view = await mount(t, ref)
  assert.equal(typeof ref.current, 'function', 'the chat can open a picture in this box')
  await view.unmount()
  assert.equal(ref.current, null, 'and not once the box is gone')

  // a box without `sketch` (the mailbox reader, documents, tickets) keeps its plain paperclip
  const plain = await mount(t)
  const input = plain.el.querySelector('input[type=file]') as HTMLInputElement
  let picked = 0
  input.click = () => { picked++ }
  assert.equal(clip(plain.el).getAttribute('aria-haspopup'), null)
  await inAct(() => { clip(plain.el).click() })
  assert.equal(picked, 1, 'the paperclip opens the file picker at once')
  assert.deepEqual(menuLabels(), [], 'no fold-out')
  await attachFile(plain.el, new W.File(['x'], 'shot.png', { type: 'image/png' }))
  assert.equal(plain.el.querySelectorAll('.att-edit').length, 0, 'and no pencil')
})
