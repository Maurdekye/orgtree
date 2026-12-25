// main/window-priority.ts: a window nobody sees runs just below normal, and at normal again as soon as it is seen
// (ticket orgtree-canvas-keep-it-responsive-while-zooming-i). Fakes only: no window, no real priority.
import test from 'node:test'
import assert from 'node:assert/strict'
import { EventEmitter } from 'node:events'
import { mkdtempSync, readFileSync, rmSync } from 'node:fs'
import { createRequire } from 'node:module'
import { tmpdir } from 'node:os'
import path from 'node:path'
import { build } from 'esbuild'

const temp = mkdtempSync(path.join(tmpdir(), 'orgtree-window-priority-'))
const bundle = path.join(temp, 'window-priority.cjs')
await build({ entryPoints: ['apps/desktop/main/window-priority.ts'], outfile: bundle, bundle: true, platform: 'node', format: 'cjs' })
const { PAGE_VISIBLE_CHANNEL, prioritySwitches, WindowPriority } = createRequire(import.meta.url)(bundle)
test.after(() => rmSync(temp, { recursive: true, force: true }))

let ids = 0
function fakeWindow(pid) {
  const w = new EventEmitter(), contents = new EventEmitter()
  Object.assign(contents, { id: ++ids, pid, isDestroyed: () => w.gone === true, getOSProcessId() { return this.pid } })
  Object.assign(w, { gone: false, shown: true, small: false, webContents: contents, isDestroyed: () => w.gone, isVisible: () => w.shown, isMinimized: () => w.small,
    set(change, event) { Object.assign(w, change); w.emit(event) } })
  return w
}
function setup(over = {}) {
  const now = new Map(), calls = []
  const p = new WindowPriority({ platform: 'win32', setPriority: (pid, level) => { calls.push([pid, level]); now.set(pid, level) }, ...over })
  return { p, now, calls }
}

test('WP1 the switch is Windows only, and off Windows nothing is ever set', () => {
  assert.deepEqual(prioritySwitches('win32'), ['disable-renderer-backgrounding'])
  assert.deepEqual(prioritySwitches('darwin'), []); assert.deepEqual(prioritySwitches('linux'), [])
  for (const platform of ['darwin', 'linux']) {
    const { p, calls } = setup({ platform }), w = fakeWindow(10)
    p.track(w); w.set({ shown: false }, 'hide'); p.pageVisible(w.webContents.id, false)
    assert.deepEqual(calls, [])
    assert.equal(w.listenerCount('hide'), 0)
  }
})

test('WP2 hidden, minimized and covered go below normal; each comes back to normal', () => {
  const { p, now } = setup(), w = fakeWindow(10), id = w.webContents.id
  p.track(w); assert.equal(now.get(10), 'normal')
  w.set({ shown: false }, 'hide'); assert.equal(now.get(10), 'below')
  w.set({ shown: true }, 'show'); assert.equal(now.get(10), 'normal')
  w.set({ small: true }, 'minimize'); assert.equal(now.get(10), 'below')
  w.set({ small: false }, 'restore'); assert.equal(now.get(10), 'normal')
  p.pageVisible(id, false); assert.equal(now.get(10), 'below', 'covered: only the page knows')
  p.pageVisible(id, true); assert.equal(now.get(10), 'normal')
})

test('WP3 a process stays at normal while any of its windows is on screen', () => {
  const { p, now } = setup(), main = fakeWindow(10), popout = fakeWindow(10), other = fakeWindow(20)
  p.track(main); p.track(popout); p.track(other)
  p.pageVisible(main.webContents.id, false); assert.equal(now.get(10), 'normal', 'its popped-out panel is visible')
  popout.set({ small: true }, 'minimize'); assert.equal(now.get(10), 'below')
  assert.equal(now.get(20), 'normal', 'another process is not touched by it')
  popout.set({ small: false }, 'restore'); assert.equal(now.get(10), 'normal')
  popout.gone = true; popout.emit('closed'); assert.equal(now.get(10), 'below', 'the visible one closed')
})

test('WP4 a page that moves to another process is judged again; a strange report changes nothing', () => {
  const { p, now, calls } = setup(), w = fakeWindow(10)
  p.track(w); p.pageVisible(w.webContents.id, false)
  w.webContents.pid = 11; w.webContents.emit('did-finish-load'); assert.equal(now.get(11), 'below')
  const n = calls.length
  p.pageVisible(999_999, false); p.pageVisible(w.webContents.id, 'visible'); p.pageVisible(w.webContents.id, undefined); p.pageVisible(w.webContents.id, false)
  assert.equal(calls.length, n)
})

test('WP5 a refused priority breaks nothing, and the other processes are still set', () => {
  const set = []
  const { p } = setup({ setPriority: (pid, level) => { if (pid === 10) throw Error('EACCES'); set.push([pid, level]) } })
  const a = fakeWindow(10), b = fakeWindow(20)
  assert.doesNotThrow(() => { p.track(a); p.track(b); a.set({ shown: false }, 'hide'); b.set({ shown: false }, 'hide') })
  assert.deepEqual(set.at(-1), [20, 'below'])
  a.webContents.getOSProcessId = () => { throw Error('gone') }
  assert.doesNotThrow(() => b.set({ shown: true }, 'show')); assert.deepEqual(set.at(-1), [20, 'normal'])
})

test('WP7 a covered page that gives way to one without a report does not leave the window below normal', () => {
  for (const event of ['did-start-navigation', 'did-navigate', 'render-process-gone']) {
    const { p, now } = setup(), w = fakeWindow(10), id = w.webContents.id
    p.track(w); p.pageVisible(id, false); assert.equal(now.get(10), 'below', 'positive control')
    w.webContents.emit('did-start-navigation', { isMainFrame: false, isSameDocument: false })
    w.webContents.emit('did-start-navigation', { isMainFrame: true, isSameDocument: true })
    assert.equal(now.get(10), 'below', 'a frame inside the page, or a step within it, keeps the report')
    w.webContents.emit(event, { isMainFrame: true, isSameDocument: false }); assert.equal(now.get(10), 'normal', event)
    w.set({ shown: false }, 'hide'); assert.equal(now.get(10), 'below')
    w.set({ shown: true }, 'show'); assert.equal(now.get(10), 'normal', event + ', then shown')
    p.pageVisible(id, false); assert.equal(now.get(10), 'below', 'the new page reports for itself')
  }
})

test('WP8 every way back from minimized ends at normal, also without `restore`', () => {
  for (const event of ['restore', 'maximize', 'unmaximize', 'enter-full-screen', 'leave-full-screen', 'focus']) {
    const { p, now } = setup(), w = fakeWindow(10)
    p.track(w); w.set({ small: true }, 'minimize'); assert.equal(now.get(10), 'below')
    w.set({ small: false }, event); assert.equal(now.get(10), 'normal', event)
  }
})

test('WP9 a window loads at normal until it has been shown once', () => {
  const { p, now } = setup(), w = fakeWindow(10)
  w.shown = false
  p.track(w); w.webContents.emit('did-finish-load'); p.pageVisible(w.webContents.id, false)
  assert.equal(now.get(10), 'normal')
  p.pageVisible(w.webContents.id, true); w.set({ shown: true }, 'show'); assert.equal(now.get(10), 'normal')
  w.set({ shown: false }, 'hide'); assert.equal(now.get(10), 'below')
})

test('WP6 the app wires it: the switch before ready, every window and pop-out, and the page report from the preload', () => {
  const main = readFileSync('apps/desktop/main/index.ts', 'utf8'), preload = readFileSync('apps/desktop/preload/index.ts', 'utf8')
  assert.match(main, /for \(const sw of prioritySwitches\(process\.platform\)\) app\.commandLine\.appendSwitch\(sw\)/)
  assert.ok(main.indexOf('prioritySwitches(process.platform)') < main.indexOf('void app.whenReady().then('), 'before the app is ready')
  assert.match(main, /windowPriority\.track\(window\)/); assert.match(main, /windowPriority\.track\(child\)/)
  assert.match(main, /ipcMain\.on\(PAGE_VISIBLE_CHANNEL, \(event, visible\) => \{ if \(event\.senderFrame\) windowPriority\.pageVisible\(event\.sender\.id, visible\) \}\)/)
  assert.match(preload, /addEventListener\('pagehide', \(\) => \{ leaving = true \}\)/)
  assert.match(preload, /const pageVisible = \(\) => \{ if \(leaving\) return;/)
  assert.ok(preload.includes(`ipcRenderer.send('${PAGE_VISIBLE_CHANNEL}', document.visibilityState === 'visible')`))
})
