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
  assert.match(recovery.slice(0, 400), /automaticEngineRecoveryAllowed\(engineStoppedByUser\)/)
  const poll = INDEX.slice(INDEX.indexOf('const refresh = async () => {'))
  assert.match(poll.slice(0, 300), /if \(engineStoppedByUser\)/)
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
