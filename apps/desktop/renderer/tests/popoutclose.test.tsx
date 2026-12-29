// Production PinFrame/DeskHost closure paths with a second document. This is
// DOM/bridge evidence; it does not claim installed Electron/OS key handling.
import { flush, inAct, mountView } from './harness'
import { installBridge, removeBridge } from './shellbridge'
import test from 'node:test'
import assert from 'node:assert/strict'
import { useState } from 'react'
import { JSDOM } from 'jsdom'
import { CurrentOrg, MovableSurface, PopoutButton } from '../src/popout'
import { PinFrame, forgetModalPins, forgetModalOpenCache } from '../src/canvas/modalpin'
import { DeskHosts, DeskSlot } from '../src/canvas/deskhosts'
import type { CanvasNode } from '../src/canvas/shared'
import { beginWindowExit, endWindowExit, savedWindows } from '../src/windowlayout'
import { noteActionDocument, openSurfaces, resetActionDocument, returnWindows } from '../src/windowlife'
import type { BorrowedSurface } from '../src/windowlife'

function stage() {
  localStorage.clear(); forgetModalPins(); forgetModalOpenCache(); resetActionDocument(); endWindowExit()
  const dom = new JSDOM('<html><head></head><body></body></html>', { url: 'http://localhost/' })
  const w = dom.window as unknown as Window
  Object.defineProperties(w, { screenX: { value: 200 }, screenY: { value: 180 }, outerWidth: { value: 830 }, outerHeight: { value: 700 }, closed: { value: false, writable: true } })
  w.focus = () => {}; w.requestAnimationFrame = () => 1; w.cancelAnimationFrame = () => {}
  const nativeClose = () => { (w as unknown as { closed: boolean }).closed = true; w.dispatchEvent(new dom.window.Event('pagehide')) }
  const originalClose = w.close.bind(w)
  w.close = nativeClose
  const originalOpen = window.open
  window.open = (() => w) as typeof window.open
  const originalObserver = globalThis.MutationObserver
  globalThis.MutationObserver = dom.window.MutationObserver
  installBridge({ minimizePopout: async () => {}, toggleMaximizePopout: async () => {}, closePopout: async () => nativeClose() })
  return { w, nativeClose, tidy: () => {
    removeBridge(); window.open = originalOpen; globalThis.MutationObserver = originalObserver
    originalClose(); localStorage.clear(); endWindowExit(); resetActionDocument()
  } }
}
async function click(el: Element | null) {
  assert.ok(el, 'positive control: the actual action exists')
  await inAct(async () => { (el as HTMLElement).click(); await flush(5) })
}
const button = (doc: Document | HTMLElement, label: string) => doc.querySelector(`button[aria-label="${label}"]`)
const row = (kind: string) => savedWindows().find(r => r.kind === kind)
const noWindows = () => assert.equal(openSurfaces().length, 0, 'all native registrations cleaned')

for (const route of ['header', 'pagehide', 'poll'] as const) {
  test(`modal ${route} Close dismisses once, saves closed geometry and keeps the draft`, async () => {
    const s = stage(); let closes = 0
    function Modal() {
      const [visible, setVisible] = useState(true)
      return <CurrentOrg.Provider value="org">{visible && <PinFrame kind="close-fixture" title="Fixture" panel="settings"
        close={() => { closes++; setVisible(false) }}><input aria-label="draft" defaultValue="kept draft" /></PinFrame>}</CurrentOrg.Provider>
    }
    const v = await mountView(<Modal />, el => el)
    try {
      await click(button(v.el, 'Open in new window'))
      const input = s.w.document.querySelector<HTMLInputElement>('input')!
      assert.equal(input.value, 'kept draft'); assert.equal(row('close-fixture')?.open, true)
      if (route === 'header') await click(button(s.w.document, 'Close window'))
      else await inAct(async () => {
        if (route === 'pagehide') s.nativeClose()
        else (s.w as unknown as { closed: boolean }).closed = true
        await new Promise(resolve => setTimeout(resolve, 300)); await flush(5)
      })
      assert.equal(closes, 1, 'owner close called once')
      assert.equal(v.el.querySelector('input'), null, 'modal never returns to main')
      assert.equal(document.querySelector('.popout-recovery'), null)
      assert.equal(input.value, 'kept draft', 'dismissal does not erase content')
      assert.equal(row('close-fixture')?.open, false)
      assert.deepEqual(row('close-fixture')?.rect, { x: 200, y: 180, width: 830, height: 700 })
      noWindows()
    } finally { await v.unmount(); s.tidy() }
  })
}

test('modal explicit Pop in returns the SAME input once without dismissing', async () => {
  const s = stage(); let closes = 0
  const v = await mountView(<CurrentOrg.Provider value="org"><PinFrame kind="close-fixture" title="Fixture" panel="settings"
    close={() => closes++}><input defaultValue="kept draft" /></PinFrame></CurrentOrg.Provider>, el => el)
  try {
    await click(button(v.el, 'Open in new window'))
    const input = s.w.document.querySelector('input')!
    await click(button(s.w.document, 'Return to main window'))
    assert.ok(v.el.contains(input)); assert.equal(closes, 0); assert.equal(row('close-fixture')?.open, false); noWindows()
  } finally { await v.unmount(); s.tidy() }
})

test('returnWindows and main-window exit preserve restoration instead of dismissing the modal', async () => {
  for (const exit of [false, true]) {
    const s = stage(); let closes = 0
    const v = await mountView(<CurrentOrg.Provider value="org"><PinFrame kind="close-fixture" title="Fixture" panel="settings"
      close={() => closes++}><input defaultValue="draft" /></PinFrame></CurrentOrg.Provider>, el => el)
    try {
      await click(button(v.el, 'Open in new window')); const input = s.w.document.querySelector('input')!
      await inAct(async () => { if (exit) { beginWindowExit(); s.nativeClose() } else returnWindows('org'); await flush(5) })
      assert.ok(v.el.contains(input)); assert.equal(closes, 0)
      assert.equal(row('close-fixture')?.open, exit, 'exit preserves the open arrangement'); noWindows()
    } finally { await v.unmount(); s.tidy() }
  }
})

test('temporary borrow still preserves the open row and restores the same content', async () => {
  const s = stage(); let closes = 0
  const v = await mountView(<MovableSurface kind="borrow-fixture" title="Borrow" org="org" onDismiss={() => closes++}>
    <input defaultValue="draft" /><PopoutButton /></MovableSurface>, el => el)
  try {
    await click(button(v.el, 'Open in new window')); const input = s.w.document.querySelector('input')!
    let borrowed!: BorrowedSurface
    await inAct(async () => { borrowed = openSurfaces()[0].borrow!(); await flush(5) })
    assert.ok(v.el.contains(input)); assert.equal(row('borrow-fixture')?.open, true); assert.equal(closes, 0)
    ;(s.w as unknown as { closed: boolean }).closed = false
    await inAct(async () => { borrowed.restore(); await flush(5) })
    assert.equal(s.w.document.querySelector('input'), input); assert.equal(closes, 0)
  } finally { await v.unmount(); s.tidy() }
})

// A desk window is ONE MORE PLACE showing the desk (4.6.1, USER 2026-11-15 mbf1f1ca2cfe9): the place it was popped
// out from keeps its own live desk, the window stays when that place goes, and its Close or Return ends only it.
for (const explicit of [false, true]) {
  test(`a desk window: ${explicit ? 'Return to main window with no place left goes to the agent' : 'native Close ends only the window and goes nowhere'}`, async () => {
    const s = stage(); let jumps = 0
    const node = { id: 'writer', generation: 3, tier: 'opus', charter: 'write', state: 'live', children: [], turns: [], seat: 1, grant: 0, free: 0, tasks: 0 } as unknown as CanvasNode
    const map = new Map([[node.id, node]])
    const view = (slot: boolean) => <DeskHosts map={map} slug="org">{slot && <DeskSlot node={node} map={map} slug="org"
      op={async () => ({})} toast={() => {}} pub={false} onJump={() => jumps++} />}</DeskHosts>
    const v = await mountView(view(true), el => el)
    try {
      const place = v.el.querySelector('textarea')
      assert.ok(place, 'control: the place shows a live desk')
      await click(button(v.el, 'Open in new window'))
      assert.ok(s.w.document.querySelector('textarea'), 'the window has a live desk of its own')
      assert.equal(v.el.querySelector('textarea') === place, true, 'the place kept its own desk')
      await v.render(view(false)); await inAct(async () => { await flush(5) })
      assert.equal(openSurfaces().length, 1, 'the window stays when the place goes')
      if (explicit) await click(button(s.w.document, 'Return to main window'))
      else await inAct(async () => { s.nativeClose(); await flush(5) })
      assert.equal(jumps, explicit ? 1 : 0)
      assert.equal(document.querySelector('.popout-recovery'), null)
      noWindows()
      await v.render(view(true)); await inAct(async () => { await flush(5) })
      assert.ok(v.el.querySelector('textarea'), 'a place opened again shows the desk')
    } finally { await v.unmount(); s.tidy() }
  })
}

test('a modal hosted in another child retains parent-lifecycle recovery', async () => {
  const s = stage(); let closes = 0
  noteActionDocument(s.w.document)
  const v = await mountView(<CurrentOrg.Provider value="org"><PinFrame kind="hosted-fixture" title="Hosted" panel="settings"
    close={() => closes++}><input defaultValue="hosted draft" /></PinFrame></CurrentOrg.Provider>, el => el)
  try {
    const input = s.w.document.querySelector('input')!
    assert.ok(input, 'modal really is hosted in the initiating child document')
    await inAct(async () => { s.nativeClose(); await flush(5) })
    assert.ok(v.el.contains(input)); assert.equal(closes, 0); noWindows()
  } finally { await v.unmount(); s.tidy() }
})

test('a child lost during adoption keeps failed-open recovery instead of dismissing its modal', async () => {
  const s = stage(); let closes = 0
  const create = s.w.document.createElement.bind(s.w.document)
  s.w.document.createElement = ((...args: Parameters<Document['createElement']>) => {
    const el = create(...args)
    const append = el.appendChild.bind(el)
    el.appendChild = ((node: Node) => {
      const result = append(node)
      if (el.className === 'popout-mount') s.nativeClose()
      return result
    }) as typeof el.appendChild
    return el
  }) as typeof s.w.document.createElement
  const v = await mountView(<CurrentOrg.Provider value="org"><PinFrame kind="close-fixture" title="Fixture" panel="settings"
    close={() => closes++}><input defaultValue="setup draft" /></PinFrame></CurrentOrg.Provider>, el => el)
  try {
    const input = v.el.querySelector('input')!
    await click(button(v.el, 'Open in new window'))
    assert.equal(closes, 0); assert.ok(v.el.contains(input)); noWindows()
    assert.match(v.el.querySelector('[role="alert"]')?.textContent ?? '', /surface could not enter|closed before/)
  } finally { await v.unmount(); s.tidy() }
})

test('a popped-out window keeps its spinners turning while the main window is minimized', async () => {
  const s = stage(), root = document.documentElement
  const v = await mountView(<CurrentOrg.Provider value="org"><PinFrame kind="hidden-main-fixture" title="Fixture" panel="settings"
    close={() => {}}><p>content</p></PinFrame></CurrentOrg.Provider>, el => el)
  try {
    root.classList.add('some-theme')
    await click(button(v.el, 'Open in new window'))
    const pop = s.w.document.documentElement
    assert.ok(pop.classList.contains('some-theme'), 'positive control: the root classes are mirrored')
    root.classList.add('win-hidden')   // mainwindow.ts, on minimize: pauses every animation under this class
    await inAct(async () => { await new Promise(r => setTimeout(r, 650)) })   // the mirror runs at least every 500 ms
    assert.equal(pop.classList.contains('win-hidden'), false, 'the popped-out window is on screen')
    assert.ok(pop.classList.contains('some-theme'))
    await click(button(s.w.document, 'Close window'))
  } finally { root.classList.remove('win-hidden', 'some-theme'); await v.unmount(); s.tidy() }
})
