// Captures Unsend in Orgtree's chats panel (@ticket:orgtree/orgtree-chats-panel-unsend-for-hub-chats-mail-hu;
// USER 2026-12-06 16:48:55Z mee0ddfbe8aa9) in the rig's guarded offscreen Electron (Session 0, muted,
// isolated/denied clipboard, CDP input only):
//   1. Pending own-agent bubbles with corner UndoIcon overlay (exact corner geometry, zero tick shift)
//      vs delivered bubble without it
//   2. Right-click bubble menu (dark + light): separator + danger UndoIcon "Unsend" at bottom; hover bar clean
//   3. Rich restore overwriting an existing draft (untruncated body, surviving attachment, reply bar,
//      armed notice bell, missing-attachment toast, chat preview fallback)
//   4. Ctrl+Z in an empty box (unsends newest own message silently) and closed-window refusal (keeps bubble + draft)
//   5. Waiting project queue job Unsend in a project chat (crew)
//
//   node dm-unsend-visual.mjs <build-output> <evidence> <node_modules> [--expect]
delete process.env.ELECTRON_RUN_AS_NODE
import { createRequire } from 'node:module'
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { createServer } from 'node:http'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import assert from 'node:assert/strict'
import { runDesktop } from '../../../../tools/rig/desktop.mjs'

const here = path.dirname(fileURLToPath(import.meta.url))
const [outputArg, evidenceArg, dependenciesArg, flag] = process.argv.slice(2)
if (!outputArg || !evidenceArg || !dependenciesArg) {
  throw new Error('Supply build-output, evidence and the real dependency root (a node_modules folder)')
}
const output = path.resolve(outputArg), evidence = path.resolve(evidenceArg), dependencies = path.resolve(dependenciesArg)
const require = createRequire(path.join(dependencies, '../package.json'))
const esbuild = require('esbuild')
mkdirSync(output, { recursive: true }); mkdirSync(evidence, { recursive: true })
const built = await esbuild.build({
  entryPoints: [path.join(here, 'dm-panel-probe.tsx')],
  outfile: path.join(output, 'probe.js'),
  nodePaths: [dependencies], bundle: true, platform: 'browser', format: 'iife', jsx: 'automatic', logLevel: 'warning',
  metafile: true, loader: { '.woff2': 'dataurl', '.woff': 'dataurl', '.ttf': 'dataurl', '.png': 'dataurl', '.svg': 'dataurl' },
  define: { 'process.env.NODE_ENV': '"production"' },
})
esbuild.stop()
const reacts = Object.keys(built.metafile.inputs).filter(f => /node_modules[\\/]react[\\/]index\.js$/.test(f))
assert.equal(reacts.length, 1, `one React root in the bundle: ${JSON.stringify(reacts)}`)
let componentCss = ''
try { componentCss = readFileSync(path.join(output, 'probe.css'), 'utf8') } catch { /* none */ }
const css = readFileSync(path.join(here, '../src/styles.css'), 'utf8') + '\n' + componentCss
  + '\n.dm-probe-bar{position:fixed;top:8px;left:12px;z-index:5;display:flex;align-items:center;gap:10px;font-size:12px}\n'
assert.match(css, /\.ctxmenu-item\.has-icon/, 'context menu icon styling present')

// ------------------------------------------------------------ synthetic engine
const now = Date.now(), M = 60e3, H = 60 * M, D = 24 * H
const ago = ms => new Date(now - ms).toISOString()
const USER = '@user'
const grant = grantee => ({ grantee, grantor: USER, granted_at: ago(9 * D), reason: '' })
const mail = (id, from, when, body, extra = {}) => ({ id, from, at: ago(when), kind: 'message', body, ...extra })
const sent = (id, to, when, body, extra = {}) => ({ id, from: USER, to, at: ago(when), kind: 'message', body, ...extra })

const FULL_RICH_BODY = 'Please double-check the release checklist before we tag 4.10.0-alpha.1.'
const world = {
  audiences: [grant('worker'), grant('solo'), grant('crew')],
  delivered: [
    mail('w1', 'worker', 90 * M, 'Ready whenever you want me to run the checklist.'),
  ],
  pending: [],
  sent: [
    sent('u-deliv', 'worker', 80 * M, 'Earlier message already picked up by worker.', { delivered: true }),
    sent('u-race', 'worker', 12 * M, 'This message was picked up right as you clicked Unsend.', { delivered: false }),
    sent('u-ctrlz', 'worker', 8 * M, 'Quick follow-up to unsend via Ctrl+Z.'),
    sent('u-rich', 'worker', 4 * M, 'Please double-check the release checklist…', {
      truncated: true,
      delivered: false,
      notice: true,
      attachments: [
        { name: 'checklist.md', path: 'uploads/mine/worker/u1-checklist.md', bytes: 2048 },
        { name: 'gone.png', path: 'uploads/mine/worker/u2-gone.png', bytes: 420 },
      ],
      replies: [
        { id: 'w1', kind: 'mail', from: 'worker', gist: 'Ready whenever you want me to run the checklist.' },
      ],
    }),
    sent('p-held', 'crew', 20 * M, 'Earlier project job already claimed.', { delivered: true, queue: { held_by: 'member' } }),
    sent('p-wait', 'crew', 5 * M, 'Waiting project queue job ready to unsend.', { delivered: false }),
  ],
}
// Mark u-ctrlz pending explicitly
world.sent.find(m => m.id === 'u-ctrlz').delivered = false

const calls = []
const html = `<!doctype html><meta charset="utf-8"><title>dm unsend probe</title><link rel="stylesheet" href="/probe.css">`
  + `<div id="root"></div><script>window.__dmAt=${JSON.stringify(ago(30 * M))}</script><script src="/probe.js"></script>`

const server = createServer(async (req, res) => {
  const url = new URL(req.url, 'http://x')
  const send = (body, type = 'application/json', status = 200) => {
    res.writeHead(status, { 'Content-Type': type })
    res.end(typeof body === 'string' || Buffer.isBuffer(body) ? body : JSON.stringify(body))
  }
  if (url.pathname === '/') return send(html, 'text/html')
  if (url.pathname === '/probe.js') return send(readFileSync(path.join(output, 'probe.js')), 'text/javascript')
  if (url.pathname === '/probe.css') return send(css, 'text/css')
  if (url.pathname === '/__calls') return send(calls)
  if (url.pathname === '/__state') return send({ unread: world.pending.length, granted: world.audiences.map(g => g.grantee) })
  if (!url.pathname.startsWith('/api/')) return send('not found', 'text/plain', 404)
  let body = null
  if (req.method !== 'GET') {
    const chunks = []
    for await (const c of req) chunks.push(c)
    const text = Buffer.concat(chunks).toString('utf8')
    try { body = text ? JSON.parse(text) : null } catch { body = { raw: text.length } }
    calls.push({ method: req.method, path: url.pathname, body })
  }
  const p = url.pathname.replace(/^\/api\/orgs\/mine/, '')
  if (!url.pathname.startsWith('/api/orgs/mine')) return send({})
  if (p === '/audiences') return send({ audiences: world.audiences, requests: [] })
  if (p === '/inbox/read') return send({ read: 0 })
  if (/\/transfers$/.test(p)) return send({ transfers: [], next_cursor: null })
  if (/\/mention-candidates/.test(p)) return send({ items: [], next_cursor: null, nodes: [], outside: [] })

  const retract = req.method === 'DELETE' ? p.match(/^\/nodes\/([^/]+)\/mail\/([^/]+)$/) : null
  if (retract) {
    const mid = decodeURIComponent(retract[2])
    if (mid === 'u-race') {
      return send({ detail: "Already read, so it can't be unsent" }, 'application/json', 409)
    }
    const row = world.sent.find(m => m.id === mid)
    if (!row || row.retracted) return send({ detail: 'Already unsent' }, 'application/json', 409)
    row.retracted = true
    delete row.delivered
    if (mid === 'u-rich') {
      return send({
        retracted: mid,
        body: FULL_RICH_BODY,
        missing_attachments: ['gone.png'],
        missing_paths: ['uploads/mine/worker/u2-gone.png'],
      })
    }
    return send({ retracted: mid, body: row.body })
  }

  if (p === '/inbox') {
    const folder = url.searchParams.get('folder')
    if (folder === 'chat') {
      const peer = url.searchParams.get('peer')
      return send({
        pending: world.pending.filter(m => m.from === peer),
        delivered: world.delivered.filter(m => m.from === peer),
        sent: world.sent.filter(m => m.to === peer),
        next_cursor: null,
      })
    }
    return send({ pending: world.pending, delivered: world.delivered, sent: world.sent, next_cursor: null })
  }
  if (/^\/nodes\/[^/]+\/file$/.test(p)) return send('synthetic file', 'application/octet-stream')
  return send({})
})

await new Promise(resolve => server.listen(0, '127.0.0.1', resolve))
let result
try {
  result = await runDesktop(
    { dir: evidence, url: `http://127.0.0.1:${server.address().port}`, token: '', org: '', run: { ui: 'dm-unsend-probe' } },
    path.join(here, 'dm-unsend-visual.cjs'),
    { out: path.join(evidence, 'desktop'), timeout: 300000, electron: path.join(dependencies, 'electron/dist/electron.exe') },
  )
} finally { server.close() }
result.engineCalls = calls
writeFileSync(path.join(evidence, 'result.json'), JSON.stringify(result, null, 2))
if (!result.ok) { console.log(JSON.stringify({ ok: false, error: result.error, out: evidence })); process.exit(1) }

const errors = result.consoleErrors.filter(e => !/Electron Security Warning/.test(e))
const v = result.value
let checked = 0
if (flag === '--expect') {
  const ok = (cond, what) => { assert.ok(cond, what); checked++ }
  const eq = (a, b, what) => { assert.deepEqual(a, b, what); checked++ }
  eq(errors, [], 'no page errors')
  // 1. Corner UndoIcon geometry + tick parity
  eq(v.corners.pendingTitle, 'Unsend')
  eq(v.corners.pendingAria, 'Unsend')
  eq(v.corners.pendingHasSvg, true)
  eq(v.corners.deliveredHasCorner, false)
  ok(v.corners.top >= 0 && v.corners.top <= 2 && v.corners.right >= 0 && v.corners.right <= 2,
    `corner button at bubble top-right (${JSON.stringify(v.corners)})`)
  ok(v.corners.width >= 16 && v.corners.height >= 16, 'hit area >= 16x16')
  // 2. Bubble menu (dark & light) + clean hover bar
  eq(v.hover, ['Reply', 'Forward', 'Copy message text'], 'hover bar stays clean')
  for (const theme of ['dark', 'light']) {
    const m = v.menu[theme]
    eq(m.lastLabel, 'Unsend', `${theme}: Unsend is last`)
    eq(m.hasRetract, false, `${theme}: no Retract label`)
    eq(m.danger, true, `${theme}: danger class set`)
    eq(m.hasIcon, true, `${theme}: UndoIcon rendered`)
    eq(m.precededBySep, true, `${theme}: separator precedes Unsend`)
  }
  // 3. Rich restore overwriting draft
  eq(v.restored.richGone, true, 'u-rich removed from timeline')
  eq(v.restored.draft, FULL_RICH_BODY, 'untruncated body overwrote existing draft')
  eq(v.restored.chips, ['checklist.md'], 'surviving attachment restored; missing omitted')
  eq(v.restored.replies, ['Ready whenever you want me to run the checklist.'], 'reply bar restored')
  eq(v.restored.noticeArmed, true, 'notice toggle restored as armed')
  ok(v.restored.toasts.includes("Message unsent — couldn't restore gone.png"), `missing toast (${JSON.stringify(v.restored.toasts)})`)
  // 4. Ctrl+Z empty box + closed-window refusal
  eq(v.ctrlz.gone, true, 'u-ctrlz unsent via Ctrl+Z')
  eq(v.ctrlz.draft, 'Quick follow-up to unsend via Ctrl+Z.')
  eq(v.refusal.stays, true, 'raced bubble stays in timeline')
  eq(v.refusal.draft, 'Keep this draft on refusal', 'draft kept intact on refusal')
  ok(v.refusal.toasts.includes("Already read, so it can't be unsent"), `refusal toast (${JSON.stringify(v.refusal.toasts)})`)
  // 5. Project waiting job unsend
  eq(v.project.waitingHasCorner, true)
  eq(v.project.heldHasCorner, false)
  eq(v.project.afterGone, true)
  eq(v.project.draft, 'Waiting project queue job ready to unsend.')
  eq(v.shots.length, 6)
}
console.log(JSON.stringify({ ok: true, expect: flag === '--expect', checked, shots: result.shots?.length, session: result.session, guards: result.guards, out: evidence }))
