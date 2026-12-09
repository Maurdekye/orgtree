// engine-stop.test.mjs — the user's "Stop engine" action (docket
// let-the-user-stop-the-engine-or-back-up-for-a-co, USER 2026-12-09 13:17:08Z
// m2757f120592f "just a"): stop the engine so the data folder can be copied
// consistently before an upgrade, show that it is stopped, and let nothing
// start it again on its own until the user does.
//
// NOTHING HERE STOPS OR STARTS A REAL ENGINE. The decisions live in
// apps/desktop/main/engine-stop.ts (pure), and the wiring is checked in the
// sources, as engine-restart.test.mjs does for the restart row.
//
// Run: node --test tests/engine-stop.test.mjs

import test from 'node:test'
import assert from 'node:assert/strict'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { createRequire } from 'node:module'
import { build } from 'esbuild'
import vm from 'node:vm'

const temp = fs.mkdtempSync(path.join(os.tmpdir(), 'orgtree-engine-stop-'))
const req = createRequire(import.meta.url)
async function load(name) {
  const file = path.join(temp, name.replace(/\W/g, '_') + '.cjs')
  await build({ entryPoints: [`apps/desktop/main/${name}.ts`], outfile: file, bundle: true, platform: 'node', format: 'cjs', external: ['electron'] })
  return req(file)
}
const stop = await load('engine-stop')
const { trayEngineState } = await load('engine')
const { isHoldingUrl } = await load('policy')
const read = file => fs.readFileSync(file, 'utf8')
const INDEX = read('apps/desktop/main/index.ts')
const PRELOAD = read('apps/desktop/preload/index.ts')

const READY = { state: 'ready' }
const STARTING = { state: 'starting' }
const STOPPED = { state: 'stopped', message: 'Engine stopped' }

// --------------------------------------------------------------- the rows

test('a running engine offers Stop engine beside Restart engine', () => {
  assert.deepEqual(stop.trayStopEngineState(READY, false, false, false), { label: 'Stop engine', visible: true, enabled: true })
  assert.equal(trayEngineState(READY, false, false).label, 'Restart engine')
})

test('a stopped engine offers only Start engine: there is nothing to stop', () => {
  assert.equal(stop.trayStopEngineState(STOPPED, true, false, false).visible, false)
  assert.equal(trayEngineState(STOPPED, false, false).label, 'Start engine')
})

test('Stop engine is greyed while the engine is starting, restarting, stopping or blocked', () => {
  assert.equal(stop.trayStopEngineState(STARTING, false, false, false).enabled, false)
  assert.equal(stop.trayStopEngineState(READY, false, true, false).enabled, false)
  assert.equal(stop.trayStopEngineState(READY, false, false, true).enabled, false)
})

// --------------------------------------------------------- the confirmation

test('the confirmation says every agent stops until the engine starts again, and why to stop it', () => {
  const c = stop.STOP_ENGINE_CONFIRM
  assert.deepEqual(c.buttons, ['Stop engine', 'Cancel'])
  assert.equal(c.cancelId, 1)
  const text = (c.message + ' ' + c.detail).toLowerCase()
  assert.match(text, /every agent stops/)
  assert.match(text, /until you start the engine again/)
  assert.match(text, /copy (your|the) data folder/)
  assert.match(text, /before (an|you) (update|upgrade)/)
})

// --------------------------------------------------------- the stopped page

test('every window shows a self-contained stopped page with Start engine', () => {
  const html = stop.stoppedPageHtml()
  assert.match(html, /<title>Orgtree — engine stopped<\/title>/)
  assert.match(html, /<button[^>]*data-action="start-engine"[^>]*>Start engine<\/button>/)
  assert.match(html, /You stopped the engine/)
  assert.doesNotMatch(html, /\b(src|href)=["']https?:/, 'it loads nothing: the engine that serves resources is stopped')
  // the window buttons are the holding page's, wired by the preload
  for (const label of ['Minimize window', 'Close window']) assert.match(html, new RegExp(`aria-label="${label}"`))
})

test('the stopped page is a trusted window sender, as the reconnecting page is', () => {
  const url = 'data:text/html;charset=utf-8,' + encodeURIComponent(stop.stoppedPageHtml())
  assert.equal(isHoldingUrl(url), true)
  assert.equal(isHoldingUrl('data:text/html,' + encodeURIComponent('<title>Something else</title>')), false)
})

test('the preload wires the stopped page\'s Start engine button to the start command', () => {
  assert.match(PRELOAD, /\[data-action="start-engine"\]/)
  assert.match(PRELOAD, /ipcRenderer\.invoke\('desktop:engine-start'\)/)
})

// ------------------------------------------- nothing restarts it on its own

test('automatic recovery is never allowed while the user has the engine stopped', () => {
  assert.equal(stop.automaticEngineRecoveryAllowed(true), false)
  assert.equal(stop.automaticEngineRecoveryAllowed(false), true)
})

test('both automatic recovery paths and the poll honour the user stop', () => {
  // the core-lifecycle recovery (Windows boot engine) and the attached-engine
  // reattach-or-spawn in the poll; the poll also runs the updater's idle install
  const recovery = INDEX.slice(INDEX.indexOf('coreLifecycle?.configureRecovery(async allowSpawn'))
  assert.match(recovery.slice(0, 400), /engineStopping \|\| !automaticEngineRecoveryAllowed\(engineStoppedByUser\)/)
  const poll = INDEX.slice(INDEX.indexOf('const refresh = async () => {'))
  assert.match(poll.slice(0, 300), /if \(engineStoppedByUser \|\| engineStopping\)/)
})

test('the stop uses the installer\'s graceful path, announced as a planned transition', () => {
  const body = INDEX.slice(INDEX.indexOf('const stopEngineForUser = async'))
  const head = body.slice(0, 2500)
  assert.match(head, /STOP_ENGINE_CONFIRM/)
  assert.match(head, /coreLifecycle\?\.transition\(true\)/)
  assert.match(head, /coreLifecycle\?\.stop\(\)/)
  assert.match(head, /engine\.stopGracefullyForInstaller\(/)
  assert.match(head, /engineStoppedByUser = true/)
  assert.ok(head.indexOf('STOP_ENGINE_CONFIRM') < head.indexOf('stopGracefullyForInstaller'), 'confirm before stopping')
})

test('Start engine after a user stop relaunches Orgtree, which starts the engine as at launch', () => {
  const body = INDEX.slice(INDEX.indexOf('const startEngineForUser = async'))
  assert.match(body.slice(0, 1500), /relaunchApp\(\[\], \{ interactive: true \}\)/)
  assert.match(INDEX, /handleApp\('desktop:engine-start', \(\) => startEngineForUser\(\)\)/)
  // the tray's Start engine row takes the same path while the user has it stopped
  assert.match(INDEX, /if \(engineStoppedByUser\) \{ void startEngineForUser\(\); return \}/)
})

test('the tray carries a Stop engine row right after Restart/Start engine', () => {
  assert.match(INDEX, /\{ id: 'engine-stop', label: 'Stop engine'/)
  // after the restart row (which keeps the Quit group's separator to itself), before Quit
  assert.ok(INDEX.indexOf("id: 'engine-restart'") < INDEX.indexOf("id: 'engine-stop'"))
  assert.ok(INDEX.indexOf("id: 'engine-stop'") < INDEX.indexOf("label: 'Quit Orgtree'"))
})

// ------------------------------------------------------------ agent parity

test('agents are not offered this action: no Orgtree tool stops the engine', () => {
  const defs = read('engine/rs/orgtree-engine/src/tools/defs.rs')
  assert.doesNotMatch(defs, /stop_engine|engine_stop/)
})

// ------------------------------------------- single flight, exclusive lifecycle

// The exact handler body, run in a vm with synthetic dialogs, a deferred stop and
// a held window-layout save (integration review probes for concurrent stops and
// for a competing update, quit or restart after the confirmation).
function stopHandler(overrides = {}) {
  const start = INDEX.indexOf('  const stopEngineForUser = async () => {')
  const end = INDEX.indexOf('  /** Start engine after a user stop:', start)
  assert.ok(start > 0 && end > start)
  const dialogs = [], shutdowns = []
  const ctx = vm.createContext({
    engineStoppedByUser: false, engineStopping: false, backgroundEngineRestart: false,
    updateApplying: false, quitting: false, quitAfterStop: false, installerUpgradePending: false, automaticRecoveryInFlight: false,
    relaunchScheduled: false, quitPrompting: false,
    engineLifecycleBusy: () => ctx.updateApplying || ctx.quitting, engineRestartBlocked: () => ctx.updateApplying || ctx.quitting || ctx.engineStopping,
    app: { quit: () => { ctx.quitCalls = (ctx.quitCalls ?? 0) + 1 } }, requestInstallerUpgradeShutdown: async () => { ctx.installerCalls = (ctx.installerCalls ?? 0) + 1 },
    STOP_ENGINE_CONFIRM: {}, UPDATE_DEADLINES: { layoutMs: 1 },
    INSTALLER_UPGRADE_STOP_BUDGET_MS: 1, rebuildTray() {}, bounded: x => x,
    saveWindowLayout: async () => {}, captureOpenWindowsForShutdown() {},
    records: new Map(), stoppedPageHtml: () => '',
    dialog: { showMessageBox: () => new Promise(resolve => dialogs.push(resolve)) },
    engine: { status: { state: 'ready' }, restartInProgress: false,
      stopGracefullyForInstaller: () => new Promise(resolve => shutdowns.push(resolve)) },
    coreLifecycle: { transition: async () => {}, stop() {}, start() {} },
    ...overrides,
  })
  return { ctx, dialogs, shutdowns, run: vm.runInContext(INDEX.slice(start, end) + '\nstopEngineForUser', ctx) }
}

test('a second Stop engine while one is being confirmed or run never starts a second stop', { timeout: 5000 }, async () => {
  const h = stopHandler()
  const first = h.run(), second = h.run()
  await new Promise(setImmediate)
  assert.equal(h.dialogs.length, 1, 'one confirmation at a time')
  h.dialogs[0]({ response: 0 })
  await new Promise(setImmediate)
  const third = h.run()
  await new Promise(setImmediate)
  assert.equal(h.shutdowns.length, 1, 'a click during the stop does not enter it again')
  assert.equal(h.dialogs.length, 1)
  for (const resolve of h.shutdowns) resolve(true)
  await Promise.all([first, second, third])
  assert.equal(h.ctx.engineStoppedByUser, true)
})

test('a restart, update or quit that began while the dialog was open wins: the confirmed stop does nothing', { timeout: 5000 }, async () => {
  const h = stopHandler()
  const first = h.run()
  await new Promise(setImmediate)
  h.ctx.engine.restartInProgress = true
  h.dialogs[0]({ response: 0 })
  await first
  assert.equal(h.shutdowns.length, 0)
  assert.equal(h.ctx.engineStoppedByUser, false)
  assert.equal(h.ctx.engineStopping, false, 'the row is usable again')
})

test('Cancel leaves everything as it was', { timeout: 5000 }, async () => {
  const h = stopHandler()
  const first = h.run()
  await new Promise(setImmediate)
  h.dialogs[0]({ response: 1 })
  await first
  assert.equal(h.shutdowns.length, 0)
  assert.equal(h.ctx.engineStopping, false)
})

for (const competing of ['update', 'quit', 'restart']) {
  test(`${competing === 'update' ? 'an' : 'a'} ${competing} that begins after the confirmation, while the windows are being saved, wins: nothing stops`, { timeout: 5000 }, async () => {
    let finishLayout
    const h = stopHandler({ saveWindowLayout: () => new Promise(resolve => { finishLayout = resolve }) })
    const effects = []
    h.ctx.coreLifecycle = { transition: async () => { effects.push('transition') }, stop: () => effects.push('stop watch'), start: () => effects.push('start watch') }
    const run = h.run()
    await new Promise(setImmediate)
    h.dialogs[0]({ response: 0 })
    await new Promise(setImmediate)
    assert.equal(typeof finishLayout, 'function', 'the layout save is in progress')
    if (competing === 'update') h.ctx.updateApplying = true
    if (competing === 'quit') h.ctx.quitting = true
    if (competing === 'restart') h.ctx.engine.restartInProgress = true
    finishLayout()
    await run
    assert.deepEqual(effects, [])
    assert.equal(h.shutdowns.length, 0)
    assert.equal(h.ctx.engineStoppedByUser, false)
    assert.equal(h.ctx.engineStopping, false)
  })
}

test('while a stop is in flight nothing else takes the engine: restart, data move, update, quit and installer wait or refuse', () => {
  // restart rows, the hung-engine restart, the background restart and a data move all read engineRestartBlocked
  assert.match(INDEX, /const engineRestartBlocked = \(\) => !engineRestartOptions \|\| quitting \|\| updateApplying \|\| installerUpgradeShutdown \|\| dataMoveInFlight \|\| engineStopping\r?$/m)
  assert.match(INDEX, /const engineLifecycleBusy = \(\) => !engineRestartOptions \|\| quitting \|\| updateApplying \|\| installerUpgradeShutdown \|\| dataMoveInFlight\r?$/m)
  // the update hand-off refuses while a stop is in flight (the idle path retries later)
  assert.match(INDEX, /if \(updateApplying \|\| quitting \|\| engineStopping\) return/)
  // a quit asked during the stop is replayed once the stop has finished
  assert.match(INDEX, /if \(engineStopping\) \{ quitAfterStop = true; return \}/)
  // an installer's upgrade request is deferred and replayed the same way
  const installer = INDEX.slice(INDEX.indexOf('const requestInstallerUpgradeShutdown = async () => {'))
  assert.match(installer.slice(0, 700), /if \(engineStopping\) \{\s*installerUpgradePending = true/)
})

test('a quit or installer upgrade asked during the stop runs once the stop has finished', { timeout: 5000 }, async () => {
  const h = stopHandler()
  const run = h.run()
  await new Promise(setImmediate)
  h.dialogs[0]({ response: 0 })
  await new Promise(setImmediate)
  h.ctx.quitAfterStop = true
  for (const resolve of h.shutdowns) resolve(true)
  await new Promise(setImmediate)
  for (const resolve of h.shutdowns) resolve(true)
  await run
  assert.equal(h.ctx.quitCalls, 1)
  const i = stopHandler()
  const run2 = i.run()
  await new Promise(setImmediate)
  i.dialogs[0]({ response: 1 })
  i.ctx.installerUpgradePending = true
  await run2
  assert.equal(i.ctx.installerCalls, 1)
})

// ------------------------------------- in-flight polls and recoveries yield to a Stop

// The attached-engine poll (no core lifecycle: Unix boot engines, older attachments) reads
// stats and checks the engine before it may reattach or spawn. A poll that was already
// waiting when the user stopped the engine must not recover it afterwards; and a Stop
// must not begin while an automatic recovery is running (integration review probe).
function pollAndStop() {
  const extract = (start, end) => { const a = INDEX.indexOf(start), b = INDEX.indexOf(end, a); assert.ok(a > 0 && b > a); return INDEX.slice(a, b) }
  let finishStats
  const calls = { stats: 0, stop: 0, recover: 0 }
  const origin = 'http://synthetic.test'
  const ctx = vm.createContext({
    engineStopping: false, engineStoppedByUser: false, quitAfterStop: false, automaticRecoveryInFlight: false,
    relaunchScheduled: false, quitPrompting: false,
    installerUpgradePending: false, backgroundEngineRestart: false, updateApplying: false,
    quitting: false, installerUpgradeShutdown: false, coreLifecycle: undefined,
    engine: {
      managed: false, origin, status: { state: 'ready' }, restartInProgress: false,
      stats: () => { calls.stats++; return new Promise(resolve => { finishStats = resolve }) },
      harnesses: async () => [], verifyAttached: async () => { ctx.engine.status.state = 'stopped' },
      recoverAttached: async () => { calls.recover++; return 'spawned' },
      stopGracefullyForInstaller: async () => { calls.stop++; ctx.engine.origin = ''; ctx.engine.status.state = 'stopped'; return true },
    },
    stats: undefined, trayHarnesses: [], initialOrigin: origin, engineOptions: {},
    appFeed: { status: 'active' }, credentialBridge: { tick() {} }, updater: { tick: async () => {} }, rebuildTray() {},
    maintenance: { hasFailures: () => false }, sandboxSealed: async () => true, relaunchApp() {}, app: { quit() {} },
    engineLifecycleBusy: () => false, automaticEngineRecoveryAllowed: stopped => !stopped,
    records: new Map(), saveWindowLayout: async () => {}, bounded: x => x, requestInstallerUpgradeShutdown: async () => {},
    captureOpenWindowsForShutdown() {}, stoppedPageHtml: () => '', dialog: { showMessageBox: async () => ({ response: 0 }) },
    STOP_ENGINE_CONFIRM: {}, UPDATE_DEADLINES: { layoutMs: 1 }, INSTALLER_UPGRADE_STOP_BUDGET_MS: 1,
  })
  const stop = vm.runInContext(extract('  const stopEngineForUser = async () => {', '  /** Start engine after a user stop:') + '\nstopEngineForUser', ctx)
  const poll = vm.runInContext(extract('      const refresh = async () => {', '        if (stats?.maintenance || maintenance.hasFailures())') + '}\nrefresh', ctx)
  return { ctx, calls, stop, poll, finish: v => finishStats(v) }
}

test('a poll already waiting when the user stops the engine does not reattach or spawn one afterwards', { timeout: 5000 }, async () => {
  const p = pollAndStop()
  const pending = p.poll()
  assert.equal(p.calls.stats, 1)
  await p.stop()
  assert.equal(p.calls.stop, 1)
  assert.equal(p.ctx.engineStoppedByUser, true)
  p.finish(null)
  await pending
  assert.equal(p.calls.recover, 0)
})

test('a Stop does not begin while an automatic recovery is running', { timeout: 5000 }, async () => {
  const p = pollAndStop()
  p.ctx.automaticRecoveryInFlight = true
  await p.stop()
  assert.equal(p.calls.stop, 0)
  assert.equal(p.ctx.engineStoppedByUser, false)
})

test('both automatic recovery paths recheck the user stop right before recovering, and mark themselves in flight', () => {
  const poll = INDEX.slice(INDEX.indexOf('const refresh = async () => {'))
  const at = poll.indexOf('engine.recoverAttached(engineOptions)')
  assert.match(poll.slice(at - 400, at), /engineStopping \|\| !automaticEngineRecoveryAllowed\(engineStoppedByUser\)/)
  assert.match(poll.slice(at - 400, at), /automaticRecoveryInFlight = true/)
  const recovery = INDEX.slice(INDEX.indexOf('coreLifecycle?.configureRecovery(async allowSpawn'))
  assert.match(recovery.slice(0, 600), /engineStopping \|\| !automaticEngineRecoveryAllowed\(engineStoppedByUser\)/)
  assert.match(recovery.slice(0, 900), /automaticRecoveryInFlight = true/)
})

test('a recovery that reconnected on a new port and is still saving windows holds off a Stop until it has relaunched', { timeout: 5000 }, async () => {
  // integration review (recovery-relaunch race): the recovery's whole continuation, through
  // its window-layout save and the relaunch, is in flight; a Stop meanwhile is refused
  const p = pollAndStop()
  const trace = []
  let finishSave
  p.ctx.engine.recoverAttached = async () => { trace.push('recovered'); p.ctx.engine.origin = 'http://other.test'; p.ctx.engine.status.state = 'ready'; return 'spawned' }
  p.ctx.saveWindowLayout = () => finishSave ? Promise.resolve() : new Promise(resolve => { finishSave = resolve })
  p.ctx.relaunchApp = () => trace.push('relaunch')
  p.ctx.app = { quit: () => trace.push('quit') }
  const pending = p.poll()
  p.finish(null)
  await new Promise(setImmediate)
  await new Promise(setImmediate)
  assert.equal(typeof finishSave, 'function', 'the recovery is saving the window layout')
  await p.stop()
  finishSave()
  await pending
  assert.deepEqual(trace, ['recovered', 'relaunch', 'quit'], 'the relaunch the recovery chose goes ahead; the Stop did not start')
  assert.equal(p.calls.stop, 0)
  assert.equal(p.ctx.engineStoppedByUser, false)
})

test('the core-lifecycle recovery keeps itself in flight through its reload or window rebuild', () => {
  const recovery = INDEX.slice(INDEX.indexOf('coreLifecycle?.configureRecovery(async allowSpawn'))
  const body = recovery.slice(0, recovery.indexOf('}, app.isPackaged)'))
  assert.match(body, /automaticRecoveryInFlight = true\s*try \{/)
  assert.ok(body.lastIndexOf('automaticRecoveryInFlight = false') > body.indexOf('await openWindow('), 'cleared only after the rebuild')
})

test('Stop engine is greyed in the tray and Runtime settings while an automatic recovery runs', () => {
  const tray = INDEX.slice(INDEX.indexOf('const refreshTrayEngine = () => {'))
  assert.match(tray.slice(0, 700), /engineStopping \|\| automaticRecoveryInFlight \|\| relaunchScheduled \|\| quitPrompting, engineRestartBlocked\(\)\)/)
  const state = INDEX.slice(INDEX.indexOf("handleApp('desktop:engine-stop-state'"))
  assert.match(state.slice(0, 400), /engineStopping \|\| automaticRecoveryInFlight \|\| relaunchScheduled \|\| quitPrompting, engineRestartBlocked\(\)\)/)
})

test('a Stop is refused once a relaunch is scheduled or a quit is waiting on its confirmation', { timeout: 5000 }, async () => {
  // integration review (deferred relaunch): the recovery scheduled a relaunch and asked to quit; the
  // quit waited on the unsaved-draft confirmation, so nothing had latched when the user pressed Stop
  const p = pollAndStop()
  const trace = []
  p.ctx.relaunchScheduled = false
  p.ctx.quitPrompting = false
  p.ctx.engine.recoverAttached = async () => { trace.push('recovered'); p.ctx.engine.origin = 'http://other.test'; p.ctx.engine.status.state = 'ready'; return 'spawned' }
  p.ctx.relaunchApp = () => { p.ctx.relaunchScheduled = true; trace.push('relaunch scheduled') }
  p.ctx.app = { quit: () => { p.ctx.quitPrompting = true; trace.push('quit pending') } }
  const pending = p.poll()
  p.finish(null)
  await pending
  assert.deepEqual(trace, ['recovered', 'relaunch scheduled', 'quit pending'])
  await p.stop()
  assert.equal(p.calls.stop, 0, 'no Stop between a scheduled relaunch and its exit')
  assert.equal(p.ctx.engineStoppedByUser, false)
  const q = pollAndStop()
  q.ctx.relaunchScheduled = false
  q.ctx.quitPrompting = true
  await q.stop()
  assert.equal(q.calls.stop, 0, 'no Stop while a quit waits on its confirmation')
})

test('relaunchApp records that a relaunch is scheduled', () => {
  const fn = INDEX.slice(INDEX.indexOf('const relaunchApp = ('))
  assert.match(fn.slice(0, 300), /relaunchScheduled = true/)
})
