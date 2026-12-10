// Closed org windows must not stay "Already open" in the org picker or reopen
// after an engine/app restart, while running custom app panels keep working
// (USER 2026-10-26) and last-window tray retention keeps working when tucked
// into the tray.
//
// Runs the ACTUAL production sections of apps/desktop/main/index.ts with the
// real OrgPlacement, orgWindowRegistry, openOrg, performClose, planRestore and
// panelCount implementations — no Electron process and no live user profile.
import test from 'node:test'
import assert from 'node:assert/strict'
import fs from 'node:fs'
import path from 'node:path'
import vm from 'node:vm'
import { fileURLToPath, pathToFileURL } from 'node:url'
import { registerHooks, stripTypeScriptTypes } from 'node:module'
import { testOutput } from './helpers/test-output.mjs'

const root = path.resolve(import.meta.dirname, '..')
const output = testOutput('ORGTREE_CLOSED_ORG_TEST_ROOT', 'closed-org-')
test.after(() => output.cleanup())

const rootUrl = pathToFileURL(root + path.sep).href
registerHooks({
  resolve(specifier, context, next) {
    if (specifier === 'electron') return { url: 'virtual:electron', shortCircuit: true }
    if (specifier.startsWith('.') && context.parentURL?.startsWith(rootUrl)) {
      const target = new URL(specifier, context.parentURL)
      if (!path.extname(target.pathname) && fs.existsSync(fileURLToPath(target) + '.ts')) {
        return next(target.href + '.ts', context)
      }
    }
    return next(specifier, context)
  },
  load(url, context, next) {
    if (url === 'virtual:electron') return { format: 'module', shortCircuit: true, source: 'export const app = {}' }
    if (url.startsWith(rootUrl) && url.endsWith('.ts')) {
      return {
        format: 'module',
        shortCircuit: true,
        source: stripTypeScriptTypes(fs.readFileSync(new URL(url), 'utf8'), { mode: 'transform', sourceUrl: url }),
      }
    }
    return next(url, context)
  },
})

const { OrgPlacement, orgOfKey, placementKey } = await import('../apps/desktop/main/org-placement.ts')
const { openOrg, orgWindowRegistry, planRestore } = await import('../apps/desktop/main/org-windows.ts')
const { performClose } = await import('../apps/desktop/main/window-close.ts')
const { panelCount } = await import('../apps/desktop/main/panel-runtime.ts')

const main = fs.readFileSync(path.join(root, 'apps/desktop/main/index.ts'), 'utf8').replaceAll('\r\n', '\n')
const section = (start, end) => {
  const a = main.indexOf(start)
  const b = main.indexOf(end, a)
  assert.ok(a >= 0 && b > a, `production source markers: ${start}`)
  return main.slice(a, b)
}

const shutdownCaptureCode = section('  const captureOpenWindowsForShutdown = ', '  let restoreWindows = ')
const openOrgsCode = section('  const lastUsed = ', '  /** WHAT THE TRAY\'S DOUBLE-CLICK')
const panelRuntimeCode = section("    handle('desktop:panel-runtime',", "    handle('desktop:sample-panels',")
const showHookCode = section("        window.on('show', publish)", "        window.on('hide', publish)")
const ownedPopoutHookCode = section("        configureWindow(window, () => engine.origin, true,", "        window.webContents.on('did-create-window', child => {")
const closeCode = section("        window.on('close', event => {", '        // ⚠ THE WINDOW IS RECOVERED')
const requestOrgCode = section('      requestOrgWindow = async', '      /** WHAT AN ORDINARY LAUNCH')
// Since 4.10.3 the recovery's body sits in try/finally (e8598b0: it stays in flight through its rebuild, so a
// user's Stop engine waits for it); the rebuilt-window code itself is unchanged.
const recoveryRebuildCode = section(
  '          // Rebuild only browser windows for a changed preload origin.',
  '\n        }\n        } finally { automaticRecoveryInFlight = false }\n      }, app.isPackaged)',
)

const run = (context, code) => new vm.Script(stripTypeScriptTypes(code, { mode: 'transform' })).runInContext(context)

let seq = 0
class FakeWindow {
  constructor(senderId, bounds, visible = true) {
    this.bounds = bounds
    this.visible = visible
    this.destroyed = false
    this.minimized = false
    this.handlers = new Map()
    this.webContents = { id: senderId, mainFrame: {}, reload() {} }
  }
  on(name, fn) {
    const list = this.handlers.get(name) || []
    list.push(fn)
    this.handlers.set(name, list)
  }
  once(name, fn) {
    const wrap = (...args) => {
      this.handlers.set(name, (this.handlers.get(name) || []).filter(h => h !== wrap))
      fn(...args)
    }
    this.on(name, wrap)
  }
  emit(name, ...args) {
    for (const fn of [...(this.handlers.get(name) || [])]) fn(...args)
  }
  isDestroyed() { return this.destroyed }
  isVisible() { return this.visible && !this.destroyed }
  isMinimized() { return this.minimized }
  isMaximized() { return false }
  getBounds() { return { ...this.bounds } }
  getNormalBounds() { return { ...this.bounds } }
  setBounds(next) { this.bounds = { ...next } }
  restore() { this.minimized = false }
  show() {
    if (this.destroyed) return
    const was = this.visible
    this.visible = true
    if (!was) this.emit('show')
  }
  focus() { if (!this.destroyed) this.emit('focus') }
  hide() {
    if (this.destroyed) return
    this.visible = false
    this.emit('hide')
  }
  close() {
    if (this.destroyed) return
    const event = { prevented: false, preventDefault() { this.prevented = true } }
    this.emit('close', event)
    if (!event.prevented) this.destroy()
  }
  destroy() {
    if (this.destroyed) return
    this.destroyed = true
    this.visible = false
    this.emit('closed')
  }
  loadURL() { return Promise.resolve() }
}

function createHarness({ exitOnClose = false } = {}) {
  const file = path.join(output.directory, `placement-${++seq}.json`)
  const placement = new OrgPlacement(file)
  const windows = orgWindowRegistry()
  const records = new Map()
  const broadcasts = []
  const awakeMap = new WeakMap()
  const handlers = new Map()
  const remembered = []
  const prefs = { exitOnClose, startupMode: 'restore' }
  let nextSender = 100
  let quitCalls = 0
  const trackPopoutCallbacks = new Map()

  const context = vm.createContext({
    console,
    placement,
    windows,
    records,
    openOrg,
    performClose,
    planRestore,
    orgOfKey,
    panelCount,
    quitting: false,
    preferences: { get: () => prefs },
    broadcastAll: ev => broadcasts.push(ev),
    sendTo() {},
    windowEvents: { record() {} },
    windowFacts: id => { const e = windows.get(id); return e && { kind: e.kind, org: e.org } },
    drainReads: () => false,
    dialog: { async showMessageBox() { return { response: 1 } } },
    CREATION_DISCARD_DIALOG: {},
    savePlacement: record => { if (record.placementKey) placement.captureWindow(record.placementKey, record.window) },
    setPanelsAwake: (win, on) => awakeMap.set(win, on),
    handle: (ch, fn) => handlers.set(ch, fn),
    app: { quit() { quitCalls++ } },
    BrowserWindow: {
      getAllWindows: () => {
        const all = []
        for (const r of records.values()) {
          if (!r.window.isDestroyed()) all.push(r.window)
          for (const child of r.owned) if (!child.isDestroyed()) all.push(child)
        }
        return all
      },
    },
    rememberOrgOpen: org => remembered.push(org),
    sandboxSealed: async () => true,
    WINDOW_SESSION_SHUT: 'shut',
    engine: { origin: 'http://127.0.0.1:1' },
    announceOwnership() {},
    adoptIdentity() {},
    bounded: p => p,
    saveWindowLayout: async () => {},
    UPDATE_LAYOUT_MS: 1,
    register() {},
    openArtifact() {},
    configureWindow: (_w, _origin, _main, _reg, _art, _ext, trackPopout) => {
      trackPopoutCallbacks.set(_w, trackPopout)
    },
    requestOrgWindow: undefined,
    revealWindow: record => {
      if (record.window.isDestroyed()) return
      if (record.window.isMinimized()) record.window.restore()
      record.window.show()
      record.window.focus()
      windows.activate(record.id)
    },
  })

  run(
    context,
    shutdownCaptureCode + '\n' + openOrgsCode + '\n' + panelRuntimeCode
      + '\nglobalThis.captureOpenWindowsForShutdown = captureOpenWindowsForShutdown;'
      + '\nglobalThis.lastUsed = lastUsed;'
      + '\nglobalThis.openOrgs = openOrgs;'
      + '\nglobalThis.publishOpenOrgs = publishOpenOrgs;',
  )
  context.buildMainWindow = (kind, org, { register: registerNow = true, visible = false, id: fixedId } = {}) => {
    const id = fixedId || `${kind}-${org || 'view'}-${++seq}`
    const senderId = ++nextSender
    const win = new FakeWindow(senderId, { x: 100 + seq * 10, y: 80, width: 1000, height: 700 }, visible)
    const key = placementKey({ kind, org })
    const record = {
      id,
      window: win,
      owned: new Set(),
      tearingDown: false,
      documentToken: '',
      runningPanels: 0,
      keptForPanels: false,
      trayHidden: false,
      finishingBackgroundClose: false,
      placementKey: key,
      popouts: { track() {} },
    }
    records.set(id, record)
    if (registerNow) windows.register({ id, senderId, window: win, kind, ...(org ? { org } : {}) })
    win.on('focus', () => windows.activate(id))
    context.__rec = record
    context.__win = win
    context.__id = id
    context.__publish = () => {}
    run(context, `(function(record, window, id, publish) { ${showHookCode}\n${ownedPopoutHookCode}\n${closeCode} })(__rec, __win, __id, __publish)`)
    win.once('closed', () => {
      records.delete(id)
      windows.forget(id)
      context.publishOpenOrgs()
    })
    if (key) {
      placement.captureWindow(key, win)
      placement.openedWindow(key)
    }
    context.publishOpenOrgs()
    return record
  }
  context.openWindow = async ({ kind, org }) => context.buildMainWindow(kind, org, { visible: false })
  run(context, requestOrgCode)

  const openAndShow = (kind, org, id) => {
    const record = context.buildMainWindow(kind, org, { visible: false, id })
    context.revealWindow(record)
    return record
  }
  const setPanels = (record, count) => handlers.get('desktop:panel-runtime')(record, count)
  const addPopout = (record, visible = true) => {
    const child = new FakeWindow(++nextSender, { x: 200, y: 120, width: 400, height: 300 }, visible)
    trackPopoutCallbacks.get(record.window)?.(`popout-${++seq}`, child)
    return child
  }
  const runOriginChangeRebuild = () => run(context, `(async () => {\n${recoveryRebuildCode}\n})()`)

  return {
    file,
    context,
    placement,
    windows,
    records,
    broadcasts,
    awakeMap,
    prefs,
    get quitCalls() { return quitCalls },
    openAndShow,
    setPanels,
    addPopout,
    runOriginChangeRebuild,
    reloadedSession: () => new OrgPlacement(file).sessionWindows(),
  }
}

test('keptForPanels close drops reopen membership, clears openOrgs and skips restart reopen while panels stay awake', () => {
  const h = createHarness({ exitOnClose: false })
  const orgtree = h.openAndShow('org', 'orgtree', 'w-orgtree')
  const works = h.openAndShow('org', 'maurdekye-works', 'w-works')
  h.setPanels(works, 1) // e.g. a parked/hidden running custom app panel

  assert.deepEqual(h.context.openOrgs().sort(), ['maurdekye-works', 'orgtree'])
  assert.deepEqual(h.reloadedSession(), ['org:orgtree', 'org:maurdekye-works'])

  h.broadcasts.length = 0
  works.window.close()

  // 2026-10-26 ruling preserved: hidden window stays alive with panels awake
  assert.equal(works.window.isDestroyed(), false, 'window stays alive in the background for its running panel')
  assert.equal(works.window.isVisible(), false)
  assert.equal(works.keptForPanels, true)
  assert.equal(h.awakeMap.get(works.window), true, 'running panels stay unthrottled')

  // Bug fix: picker no longer marks it "Already open" and restart will not reopen it
  assert.deepEqual(h.context.openOrgs(), ['orgtree'], 'openOrgs must exclude keptForPanels orgs')
  const openEvents = h.broadcasts.filter(e => e.type === 'open-orgs')
  assert.ok(openEvents.length >= 1, 'closing to keepForPanels must publish open-orgs to other windows')
  assert.deepEqual(openEvents.at(-1).data, ['orgtree'])
  assert.deepEqual(h.reloadedSession(), ['org:orgtree'], 'reopen membership must drop immediately on keepForPanels')

  // Engine/app restart shutdown snapshot must NOT re-add maurdekye-works
  h.context.captureOpenWindowsForShutdown()
  h.context.quitting = true
  assert.deepEqual(h.reloadedSession(), ['org:orgtree'], 'shutdown capture must exclude keptForPanels windows')
  const plan = planRestore(h.reloadedSession().map(key => ({ org: orgOfKey(key) })))
  assert.deepEqual(plan.windows, [{ org: 'orgtree' }], 'restart must reopen only orgtree, not maurdekye-works')
  assert.equal(orgtree.window.isVisible(), true)
})

test('reopening a keptForPanels org reveals the same window without already-open notice, restores session/openOrgs, and closes a plain Homepage', async () => {
  const h = createHarness({ exitOnClose: false })
  const orgtree = h.openAndShow('org', 'orgtree', 'w-orgtree')
  const works = h.openAndShow('org', 'maurdekye-works', 'w-works')
  h.setPanels(works, 1)
  works.window.close()
  assert.deepEqual(h.context.openOrgs(), ['orgtree'])

  // 1) Reopen from another org window's picker menu
  const fromMenu = await h.context.requestOrgWindow('maurdekye-works', orgtree.id)
  assert.equal(fromMenu.action, 'opened', 'reopening a closed keptForPanels org must not report focused/already-open')
  assert.equal(fromMenu.windowId, works.id, 'must reuse the same hidden window so its running panel iframe stays intact')
  assert.equal(works.window.isVisible(), true)
  assert.equal(works.keptForPanels, false)
  assert.deepEqual(h.context.openOrgs().sort(), ['maurdekye-works', 'orgtree'])
  assert.deepEqual(h.reloadedSession(), ['org:orgtree', 'org:maurdekye-works'])

  // 2) Close again, then reopen from a plain Homepage window
  works.window.close()
  const home = h.openAndShow('homepage', undefined, 'w-home')
  assert.deepEqual(h.context.openOrgs(), ['orgtree'])
  const fromHome = await h.context.requestOrgWindow('maurdekye-works', home.id)
  assert.equal(fromHome.action, 'opened')
  assert.equal(fromHome.windowId, works.id)
  assert.equal(works.window.isVisible(), true)
  assert.equal(home.window.isDestroyed(), true, 'plain Homepage closes when handing off to the revived background window')

  // 3) POSITIVE CONTROL: visibly open org from Homepage still reports focused and keeps Homepage
  const home2 = h.openAndShow('homepage', undefined, 'w-home-2')
  const alreadyVisible = await h.context.requestOrgWindow('maurdekye-works', home2.id)
  assert.equal(alreadyVisible.action, 'focused', 'genuinely visible org still reports focused')
  assert.equal(home2.window.isDestroyed(), false)
})

test('keptForPanels finishes closing when runningPanels reaches 0 even with no other visible window, and lastUsed skips keptForPanels', () => {
  for (const exitOnClose of [false, true]) {
    const h = createHarness({ exitOnClose })
    const orgtree = h.openAndShow('org', 'orgtree', 'w-orgtree')
    const works = h.openAndShow('org', 'maurdekye-works', 'w-works')
    h.setPanels(works, 1)

    // Focus works last, then close works (keptForPanels)
    works.window.focus()
    works.window.close()
    assert.equal(works.keptForPanels, true)
    assert.equal(h.context.lastUsed()?.id, orgtree.id, `lastUsed must skip keptForPanels (exitOnClose=${exitOnClose})`)

    if (!exitOnClose) {
      // Close orgtree to tray (now zero main windows are visible!)
      orgtree.window.close()
      assert.equal(orgtree.window.isVisible(), false)
      assert.equal(h.context.lastUsed()?.id, orgtree.id, 'tray double-click restores orgtree, never closed works')
    } else {
      // Hide orgtree directly so no main window is visible when panel stops
      orgtree.window.hide()
    }

    // Now the last panel in works powers off -> works MUST tear down and close, never re-hide or quit!
    h.setPanels(works, 0)
    assert.equal(works.window.isDestroyed(), true, `works must destroy when its last panel stops (exitOnClose=${exitOnClose})`)
    assert.equal(h.quitCalls, 0, `stopping a background panel must never quit the app (exitOnClose=${exitOnClose})`)
  }
})

test('tray-hidden last window closes when another org opens, transitions to keptForPanels if panels run, and spares visible popouts', () => {
  // Case A: unity closed as last visible window (no panels), then orgtree opens later (measured 2026-12-02 live case)
  const a = createHarness({ exitOnClose: false })
  const unity = a.openAndShow('org', 'unity', 'w-unity')
  unity.window.close()
  assert.equal(unity.window.isDestroyed(), false, 'last window tucks into tray when exitOnClose is off')
  assert.equal(unity.window.isVisible(), false)
  assert.equal(a.context.lastUsed()?.id, unity.id, 'while alone in tray, tray double-click still finds unity')
  assert.deepEqual(a.reloadedSession(), ['org:unity'], 'while alone in tray, reopen membership stays intact')

  const orgtree = a.openAndShow('org', 'orgtree', 'w-orgtree')
  assert.equal(unity.window.isDestroyed(), true, 'superseded tray-hidden window with no panels/popouts must close once orgtree opens')
  assert.deepEqual(a.context.openOrgs(), ['orgtree'])
  assert.deepEqual(a.reloadedSession(), ['org:orgtree'])
  a.context.captureOpenWindowsForShutdown()
  assert.deepEqual(a.reloadedSession(), ['org:orgtree'], 'restart after opening orgtree must not reopen unity')
  assert.equal(orgtree.window.isVisible(), true)

  // Case B: tray-hidden window with running panels transitions to keptForPanels instead of destroying its panels
  const b = createHarness({ exitOnClose: false })
  const works = b.openAndShow('org', 'maurdekye-works', 'w-works')
  b.setPanels(works, 1)
  works.window.close() // tucked in tray
  b.openAndShow('org', 'orgtree', 'w-orgtree')
  assert.equal(works.window.isDestroyed(), false, 'running panels keep the hidden window alive')
  assert.equal(works.keptForPanels, true)
  assert.deepEqual(b.context.openOrgs(), ['orgtree'])
  assert.deepEqual(b.reloadedSession(), ['org:orgtree'])
  b.context.captureOpenWindowsForShutdown()
  assert.deepEqual(b.reloadedSession(), ['org:orgtree'])

  // Case C: tray-hidden window with a visible owned popout spares the popout until it closes
  const c = createHarness({ exitOnClose: false })
  const unityPop = c.openAndShow('org', 'unity', 'w-unity-pop')
  const desk = c.addPopout(unityPop, true)
  unityPop.window.close()
  c.openAndShow('org', 'orgtree', 'w-orgtree')
  assert.equal(unityPop.window.isDestroyed(), false, 'visible owned popout must not be torn down')
  assert.equal(desk.isDestroyed(), false)
  assert.deepEqual(c.context.openOrgs(), ['orgtree'], 'hidden owner must still not appear Already open in picker')
  assert.deepEqual(c.reloadedSession(), ['org:orgtree'])
  c.context.captureOpenWindowsForShutdown()
  assert.deepEqual(c.reloadedSession(), ['org:orgtree'], 'shutdown snapshot must exclude superseded tray-hidden window')
  desk.destroy()
  assert.equal(unityPop.window.isDestroyed(), true, 'once the last visible owned popout closes, the hidden owner closes too')
})

test('shutdown capture preserves a sole tray-hidden window while still excluding keptForPanels windows', () => {
  const h = createHarness({ exitOnClose: false })
  const orgtree = h.openAndShow('org', 'orgtree', 'w-orgtree')
  const works = h.openAndShow('org', 'maurdekye-works', 'w-works')
  h.setPanels(works, 1)
  works.window.close()   // keptForPanels
  orgtree.window.close() // last visible -> trayHidden

  h.context.captureOpenWindowsForShutdown()
  assert.deepEqual(h.reloadedSession(), ['org:orgtree'],
    'quitting while tucked in tray restores orgtree only, never closed maurdekye-works')
})

test('origin-change recovery rebuild preserves keptForPanels without re-adding to session or openOrgs', async () => {
  const h = createHarness({ exitOnClose: false })
  h.openAndShow('org', 'orgtree', 'w-orgtree')
  const works = h.openAndShow('org', 'maurdekye-works', 'w-works')
  h.setPanels(works, 1)
  works.window.close()

  await h.runOriginChangeRebuild()
  const rebuiltWorks = [...h.records.values()].find(r => h.windows.get(r.id)?.org === 'maurdekye-works')
  assert.ok(rebuiltWorks, 'keptForPanels window is rebuilt hidden so its running panel can reload on the new origin')
  assert.equal(rebuiltWorks.window.isVisible(), false)
  assert.equal(rebuiltWorks.keptForPanels, true)
  assert.deepEqual(h.context.openOrgs(), ['orgtree'], 'rebuilt keptForPanels window stays out of openOrgs')
  assert.deepEqual(h.reloadedSession(), ['org:orgtree'], 'rebuilt keptForPanels window stays out of reopen session')
})
