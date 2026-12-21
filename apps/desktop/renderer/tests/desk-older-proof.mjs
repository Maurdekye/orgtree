// The follow-bottom feeds of Orgtree, mounted, in real Chromium with real input (USER 2026-12-08 mc05cd7d8a475:
// feeds lose the bottom, one fix "once and for all", and not "too sticky"; design approved mf364dac5fa5f).
//
//   node follow-proof.mjs <build-output> <evidence> <node_modules> [--phase green|red|before-live] [--scales 1,1.5] [--surfaces helper,files,chats,popout,desk,live]
//
// The page is follow-proof-probe.tsx: the REAL helper transcript, delivered-files feed, chats panel (also moved to
// another window's document by the real pop-out code) and desk transcript, each alone on the page, over the fake
// engine below. It runs in the rig's guarded offscreen Electron (Session 0, muted, off the real clipboard), once per
// device scale, and is walked by follow-proof.cjs with the browser's own scrolling: a wheel and a finger sent
// through the debugger protocol to this window only.
//
// --phase green: every check passes. --phase red: the source before the feeds moved to the shared module
// (integ/4.10.2, 8dd5cc8; copy this file, follow-proof.cjs and follow-proof-probe.tsx into its tests folder) fails
// exactly the checks listed in RED below, and passes the rest. A check that fails outside that list, or one of the
// list that passes, fails the run either way: the list is what was measured.
//
// `live` walks the two live boxes inside a desk row, which follow their own tail (decision 3): the output of a shell
// call that is running and a thought that is being written, in a desk whose turn runs. --phase before-live: the
// source before those boxes followed (integ/4.10.3 at e265cf8; copy the same three files into its tests folder)
// fails exactly the checks in BEFORE_LIVE, and passes the rest. That walk is not part of --phase red: the source
// before the module has another desk around the boxes.
//
// WebKitGTK is not run for Orgtree: its desktop is Electron (Chromium) on every platform and its web client runs in
// the user's browser. The module's own decisions for WebKit's rounding are the shared vectors (W1/W2) and Hubchat's
// WebKitGTK job, on the same bytes.
delete process.env.ELECTRON_RUN_AS_NODE
import { createRequire } from 'node:module'
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { createServer } from 'node:http'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import assert from 'node:assert/strict'
import { runDesktop } from '../../../../tools/rig/desktop.mjs'

const here = path.dirname(fileURLToPath(import.meta.url))
const [outputArg, evidenceArg, dependenciesArg, ...rest] = process.argv.slice(2)
if (!outputArg || !evidenceArg || !dependenciesArg) throw new Error('Supply build-output, evidence and the dependency root')
const flag = (name, fallback) => { const i = rest.indexOf('--' + name); return i >= 0 ? rest[i + 1] : fallback }
const phase = flag('phase', 'green')
const scales = flag('scales', '1,1.5').split(',').map(Number)
const asked = flag('surfaces', phase === 'before-live' ? 'live' : 'helper,files,chats,popout,desk,live').split(',')
// The walk through the pop-out is not part of the red phase. In the source before the module the pop-out does not
// hold here: its style code returns the surface with "Window styling failed" (popout.tsx failure route 3: an error
// event on its cloned style sheet link; measured 2 of 2 runs at 8dd5cc8), which is the pop-out's matter and not a
// feed's. What a moved feed did wrong before is in tests/surfacefeed.test.tsx, red at its own commits.
const surfaces = phase === 'red' ? asked.filter(s => s !== 'popout' && s !== 'live') : phase === 'before-live' ? asked.filter(s => s === 'live') : asked
const output = path.resolve(outputArg), evidence = path.resolve(evidenceArg), dependencies = path.resolve(dependenciesArg)
const require = createRequire(path.join(dependencies, '../package.json'))
const esbuild = require('esbuild')
mkdirSync(output, { recursive: true }); mkdirSync(evidence, { recursive: true })

// What the source before the shared module fails, per surface: measured at 8dd5cc8 on 2026-12-09, the same at
// scale 1 and at scale 1.5.
//  - helper: it had no jump control (so none showed, also for a view put at the end by something else); a move up
//    nobody announced was pulled back; it wrote under a resting finger.
//  - files: late growth was not followed; no jump control; a row growing above a reader moved their row; a move up
//    nobody announced was pulled back; the end reached by position followed again; under a finger it wrote the
//    arrival and then did not follow the growth.
//  - chats: a move up nobody announced and a finger's 25 px were pulled back (it followed again under 80 px from the
//    end, by position); it wrote under a resting finger; a reader put back in the middle (unpin) stood elsewhere.
//  - desk: late growth was not followed (so neither was the growth under a finger, once it lifted); a move up
//    nobody announced was pulled back; the jump control showed at the very end with nothing new.
// It passed what the module must still pass: every wheel and finger move up staying put, both returns, the pushes
// at the end (it followed by position, so the engine's own end 1 px short never showed), the pin while following.
const RED = {
  helper: ['pill-shows', 'no-input-stays', 'position-is-not-return', 'held-under-finger'],
  files: ['late-growth', 'pill-shows', 'row-stays', 'no-input-stays', 'position-is-not-return', 'held-under-finger'],
  chats: ['no-input-stays', 'position-is-not-return', 'finger-drag-stays', 'held-under-finger', 'unpin-keeps-reader'],
  desk: ['late-growth', 'no-input-stays', 'pill-hides-at-end', 'held-under-finger'],
}

// What the source before the live boxes followed fails in their walk: measured at e265cf8 on 2026-12-09, the same at
// scale 1 and at scale 1.5. Neither box followed its text: it stood at its top, with the newest lines under its own
// fold. So a wheel or a finger inside it had nothing of the box's to move and moved the desk instead, which let go
// (the checks after that start from a desk that reads); and neither box had a pill. It passes what must still
// pass: the desk following while a box grows to its cap, the desk's own pill, and the plain final result.
const BEFORE_LIVE = { live: ['shell-follows', 'shell-wheel-up-moves', 'shell-wheel-is-the-box-own', 'shell-reader-stays', 'shell-pill-shows',
  'desk-still-follows', 'shell-pill-returns', 'shell-wheel-back-follows', 'shell-finger-moves', 'shell-no-input-stays', 'box-at-its-top-hands-on',
  'thought-follows', 'thought-wheel-up-moves', 'thought-reader-stays', 'thought-pill-shows', 'thought-pill-returns', 'desk-follows-to-the-end'] }

// The page shows the feeds' own scroll log with a failed check. The source before the shared module has no such
// log: its import is answered with an empty one, so the same page builds there (the red phase).
const hasModule = existsSync(path.join(here, '../src/lib/followbottom.ts'))
const logOrNone = { name: 'follow-log', setup(build) {
  build.onResolve({ filter: /[\\/]lib[\\/]followbottom$/ }, args => hasModule || !/desk-older-probe\.tsx$/.test(args.importer) ? undefined : { path: 'none', namespace: 'follow-log' })
  build.onLoad({ filter: /.*/, namespace: 'follow-log' }, () => ({ contents: 'export const scrollLog = () => []', loader: 'js' }))
} }
const built = await esbuild.build({ entryPoints: [path.join(here, 'desk-older-probe.tsx')], outfile: path.join(output, 'probe.js'),
  nodePaths: [dependencies], bundle: true, platform: 'browser', format: 'iife', jsx: 'automatic', logLevel: 'warning', plugins: [logOrNone],
  metafile: true, loader: { '.woff2': 'dataurl', '.woff': 'dataurl', '.ttf': 'dataurl', '.png': 'dataurl', '.svg': 'dataurl' },
  define: { 'process.env.NODE_ENV': '"production"' } })
esbuild.stop()
const reacts = Object.keys(built.metafile.inputs).filter(f => /node_modules[\\/]react[\\/]index\.js$/.test(f))
assert.equal(reacts.length, 1, `one React root in the bundle: ${JSON.stringify(reacts)}`)
let componentCss = ''
try { componentCss = readFileSync(path.join(output, 'probe.css'), 'utf8') } catch { /* no component imported a sheet */ }
const css = readFileSync(path.join(here, '../src/styles.css'), 'utf8') + '\n' + componentCss

// ---------------------------------------------------------------------------------------- the fake engine
const T0 = Date.parse('2026-12-09T08:00:00Z'), MIN = 60e3
const USER = '@user'
const TEXT = ['Done.', 'The second batch is in: **214 rows**, 3 of them flagged for a second look.',
  'One open point before I go on:\n\n- the March total\n- the returns\n\nBoth differ from last week.', 'Noted, continuing with `step 4`.',
  'The check passed on the first run and again after the rebase, so I am treating it as stable for now and moving to the next piece of the list.']
const count = { helper: 14, files: 44, chats: 64, desk: 400 }
const stamp = i => new Date(T0 + i * 2 * MIN).toISOString()
const helper = () => ({ live: true, messages: Array.from({ length: count.helper }, (_, i) => ({ id: 'h' + i, text: `Helper step ${i}: ${TEXT[i % TEXT.length]}` })) })
const fileAt = i => ({ delivery_id: 'd' + String(i).padStart(4, '0'), name: `report-${String(i).padStart(3, '0')}.txt`, path: `out/report-${i}.txt`, bytes: 1200 + i * 37, note: null, at: stamp(i) })
const mail = i => {
  const row = { id: 'm' + String(i).padStart(4, '0'), at: stamp(i), kind: 'message', body: `Note ${i}: ${TEXT[i % TEXT.length]}` }
  return i % 5 === 4 ? { ...row, from: USER, to: 'worker' } : { ...row, from: 'worker' }
}
const shape = { notices: 0 }
const noticeRow = i => ({ role: 'system', seq: i, event_id: 'ev-n-' + i, row_id: 'mock-' + i, ts: stamp(i), text: `Agent ${i} went idle.` })
const deskRow = i => shape.notices && i % shape.notices === 0 ? noticeRow(i) : i % 9 === 3
  ? { role: 'user', seq: i, event_id: 'ev-u-' + i, row_id: 'mock-' + i, ts: stamp(i), text: `Question ${i}`,
    segments: [{ kind: 'mail', rows: [{ id: 'mu-' + i, from: USER, kind: 'message', body: `Question ${i}: what about the totals?`, at: stamp(i),
      ev: { v: 1, variant: 'ordinary.message', actor: { kind: 'user', id: USER }, object: null, engine_authored: false, body: `Question ${i}: what about the totals?` } }] }] }
  : { role: 'assistant', seq: i, event_id: 'ev-a-' + i, row_id: 'mock-' + i, ts: stamp(i), text: `Step ${i}: ${TEXT[i % TEXT.length]}` }
// A RUNNING TURN, for the walk through the live boxes inside the desk: the last message carries a shell call that is
// still running, and the engine's frame carries its output so far (`shell`: how many lines). `done`: the turn has
// ended, with the call's result. (The thought that is being written reaches the page as the engine's live events,
// which the page hands to the store itself.)
const TURN = new Date(Date.now() - 30e3).toISOString(), CALL = new Date(Date.now() - 20e3).toISOString()
const live = { on: false, shell: 0, revision: 0, done: false, queued: false }
const shellText = n => Array.from({ length: n }, (_, i) => `check ${i + 1} of the batch: ok\n`).join('')
const runningRow = () => ({ role: 'assistant', seq: count.desk, event_id: 'ev-run', row_id: 'mock-run', ts: CALL, text: 'Running the check now.',
  tools: [live.done ? { id: 'sh1', name: 'Bash', arg: 'npm run check', started_at: CALL, ended_at: new Date().toISOString(), result: shellText(live.shell), result_lines: live.shell }
    : { id: 'sh1', name: 'Bash', arg: 'npm run check', started_at: CALL }] })
const audiences = [{ grantee: 'worker', grantor: USER, granted_at: stamp(0), reason: '' }]
const requests = { chat: 0, older: 0, inbox: 0, files: 0, helper: 0, other: 0 }
const html = '<!doctype html><meta charset="utf-8"><title>follow proof</title><link rel="stylesheet" href="/probe.css"><div id="root"></div><script src="/probe.js"></script>'
const sleep = ms => new Promise(r => setTimeout(r, ms))
const server = createServer(async (req, res) => {
  const url = new URL(req.url, 'http://x')
  const send = (body, type = 'application/json', status = 200) => { res.writeHead(status, { 'Content-Type': type, 'Cache-Control': 'no-store' }); res.end(typeof body === 'string' || Buffer.isBuffer(body) ? body : JSON.stringify(body)) }
  if (url.pathname === '/') return send(html, 'text/html')
  if (url.pathname === '/probe.js') return send(readFileSync(path.join(output, 'probe.js')), 'text/javascript')
  if (url.pathname === '/probe.css') return send(css, 'text/css')
  if (url.pathname === '/control/arrive') {
    const what = url.searchParams.get('what'); count[what] += Number(url.searchParams.get('n') ?? 1)
    return send(count)
  }
  if (url.pathname === '/control/shape') { shape.notices = Number(url.searchParams.get('notices') ?? 0); return send(shape) }
  if (url.pathname === '/control/reset') { Object.assign(count, { helper: 14, files: 44, chats: 64, desk: 400 }); Object.assign(live, { on: false, shell: 0, done: false, queued: false }); return send(count) }
  if (url.pathname === '/control/live') {
    if (url.searchParams.has('shell')) live.shell = Number(url.searchParams.get('shell'))
    // a mail queued behind the running turn: a boxed row after the live wrappers (desk-follow-box-less-reply-event-wrappers-break-t)
    if (url.searchParams.has('queued')) live.queued = url.searchParams.get('queued') === '1'
    live.on = true; live.done = url.searchParams.get('done') === '1'; live.revision++
    return send(live)
  }
  if (req.method !== 'GET') { for await (const _ of req) { /* drain */ } }
  if (!url.pathname.startsWith('/api/')) return send('not found', 'text/plain', 404)
  const p = url.pathname.replace(/^\/api\/orgs\/mine/, '')
  if (/\/helpertranscript\//.test(p)) { requests.helper++; return send(helper()) }
  if (/^\/agents\/[^/]+\/files$/.test(p)) {
    requests.files++
    // newest first, 50 a page, as the engine cuts them
    const all = Array.from({ length: count.files }, (_, i) => fileAt(i)).reverse()
    const from = Number(url.searchParams.get('before') ?? 0), page = all.slice(from, from + 50)
    return send({ node: 'worker', files: page, next_cursor: from + 50 < all.length ? String(from + 50) : null })
  }
  if (/^\/nodes\/[^/]+\/chat$/.test(p)) {
    requests.chat++
    const last = Number(url.searchParams.get('last')) || 8, before = url.searchParams.get('before')
    const afterArg = url.searchParams.get('after')
    if (afterArg && !before) {
      requests.after = (requests.after ?? 0) + 1
      const seen = Number(afterArg.split(':')[1])
      const rows = Array.from({ length: count.desk }, (_, i) => deskRow(i)).filter(r => r.seq > seen)
      return send({ busy: false, queued: 0, responding: false, last_error: null, occupancy: 1000, messages: rows, message_updates: [], live: [], draft_epoch: 'boot0:0',
        mail_pending: 0, pending_mail: [], windowed: true, incremental: true, has_older: false, before: null, after: `${count.desk}:${count.desk - 1}`, conversation_id: 'a1' })
    }
    // an older page takes a moment, so the walker can see where the reader was before it lands
    if (before) { requests.older++; await sleep(450) }
    const all = Array.from({ length: count.desk }, (_, i) => deskRow(i))
    if (live.on) all.push(runningRow())
    const available = before ? all.filter(row => row.seq < Number(before)) : all
    const messages = available.slice(-last)
    const older = available.length > messages.length
    const running = live.on && !live.done
    return send({ busy: running, queued: 0, responding: running, last_error: null, occupancy: 1000, messages, live: [], draft_epoch: 'boot0:0',
      mail_pending: live.queued ? 1 : 0, pending_mail: live.queued && running ? [{ id: 'q1', from: USER, kind: 'message', body: 'One more thing once this is done: check the April totals too.', at: TURN, delivery: 'queued' }] : [], windowed: true, has_older: older, before: older ? String(messages[0].seq) : null, conversation_id: 'a1', ...(before ? {} : { after: `${count.desk}:${count.desk - 1}` }),
      ...(running ? { turn_started_at: TURN, turn_activity: true,
        shell_output: { turn_started_at: TURN, revision: live.revision, tools: live.shell ? [{ id: 'sh1', text: shellText(live.shell), truncated: false, kind: 'execute' }] : [] } } : {}) })
  }
  if (p === '/audiences') return send({ audiences, requests: [] })
  if (p === '/inbox/read') return send({ read: 0 })
  if (/\/transfers$/.test(p)) return send({ transfers: [], next_cursor: null })
  if (p === '/inbox') {
    requests.inbox++
    const all = Array.from({ length: count.chats }, (_, i) => mail(i))
    const delivered = all.filter(m => m.from !== USER), sent = all.filter(m => m.from === USER)
    const ids = url.searchParams.get('ids')
    if (ids) { const want = JSON.parse(ids); return send({ pending: [], delivered: delivered.filter(m => want.includes(m.id)), sent: sent.filter(m => want.includes(m.id)), refreshed_ids: want }) }
    if (url.searchParams.get('folder') === 'chat') {
      const rows = url.searchParams.get('peer') === 'worker' ? all.slice().reverse() : []
      const from = Number(url.searchParams.get('before') ?? 0), page = rows.slice(from, from + 50)
      return send({ pending: [], delivered: page.filter(m => m.from !== USER), sent: page.filter(m => m.from === USER), next_cursor: from + 50 < rows.length ? String(from + 50) : null })
    }
    return send({ pending: [], delivered, sent, next_cursor: null })
  }
  requests.other++
  return send({ ok: true })
})
await new Promise(resolve => server.listen(0, '127.0.0.1', resolve))

const runs = []
try {
  for (const scale of scales) {
    const out = path.join(evidence, 'scale-' + String(scale).replace('.', '_'))
    const r = await runDesktop({ dir: evidence, url: `http://127.0.0.1:${server.address().port}`, token: '', org: '', run: { ui: 'follow-proof-probe' } },
      path.join(here, 'desk-older-proof.cjs'), { out, timeout: 900000, preset: '1300x820', electron: path.join(dependencies, 'electron/dist/electron.exe'), args: { scale, surfaces, variants: flag('variants', 'plain') } })
    runs.push({ scale, ...r })
  }
} finally { server.close() }

// ------------------------------------------------------------------------------------------ the verdict
const lines = [], problems = []
for (const run of runs) {
  if (!run.ok) { problems.push(`scale ${run.scale}: the walk did not finish: ${String(run.error).slice(0, 400)}`); continue }
  if (run.session.electron !== 0) problems.push(`scale ${run.scale}: the window ran in session ${run.session.electron}, not Session 0`)
  if (run.guards?.muted !== true || run.guards?.clipboardStub !== true) problems.push(`scale ${run.scale}: guards ${JSON.stringify(run.guards)}`)
  for (const surface of surfaces) {
    const checks = run.value.checks.filter(c => c.surface === surface)
    const failed = checks.filter(c => !c.ok).map(c => c.name)
    const want = phase === 'red' ? RED[surface] ?? [] : phase === 'before-live' ? BEFORE_LIVE[surface] ?? [] : []
    const unexpected = failed.filter(n => !want.includes(n)), missing = want.filter(n => !failed.includes(n) && checks.some(c => c.name === n))
    lines.push(`scale ${run.scale} ${surface}: ${checks.length - failed.length}/${checks.length} pass` + (failed.length ? `; failed: ${failed.join(', ')}` : ''))
    if (!checks.length) problems.push(`scale ${run.scale} ${surface}: no check ran`)
    for (const n of unexpected) { const c = checks.find(x => x.name === n); problems.push(`scale ${run.scale} ${surface}: ${n} FAILED: ${c.title} ${JSON.stringify(c.detail).slice(0, 300)}`) }
    for (const n of missing) problems.push(`scale ${run.scale} ${surface}: ${n} passed, and the source before the change is expected to fail it`)
  }
}
const summary = { ok: problems.length === 0, phase, scales, surfaces, lines, problems, requests,
  runs: runs.map(r => ({ walks: r.value?.runs, scale: r.scale, ok: r.ok, session: r.session, guards: r.guards, facts: r.value?.facts, checks: r.value?.checks, shots: r.shots?.map(s => path.basename(s.file)), error: r.error, consoleErrors: r.consoleErrors?.slice(0, 8) })) }
writeFileSync(path.join(evidence, 'follow-proof.json'), JSON.stringify(summary, null, 2))
for (const l of lines) console.log(l)
for (const p of problems) console.log('PROBLEM ' + p)
console.log(JSON.stringify({ ok: summary.ok, phase, checks: runs.reduce((n, r) => n + (r.value?.checks.length ?? 0), 0), out: evidence }))
process.exit(summary.ok ? 0 : 1)
