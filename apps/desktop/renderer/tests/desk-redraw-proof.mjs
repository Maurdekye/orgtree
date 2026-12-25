// How long one change in the org blocks a desk with a long transcript, in real Chromium (ticket
// orgtree-canvas-keep-it-responsive-while-zooming-i: an open desk drew its whole transcript again for changes that
// touched none of it).
//
//   node desk-redraw-proof.mjs <build-output> <evidence> <node_modules> [--rows 400] [--times 5] [--events ticket,tokens,row,refresh,tree,think]
//
// The page is desk-redraw-probe.tsx over the fake engine below, in the rig's guarded offscreen Electron. It prints one
// line per kind of change; compare two sources by running the same command in each. DESK_REAL=<file> uses real
// transcript rows (JSON lines of the engine's chat rows with `seq`) from the runner's own scratch instead of the
// synthetic ones; such a file is never committed.
delete process.env.ELECTRON_RUN_AS_NODE
import { createRequire } from 'node:module'
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { createServer } from 'node:http'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { runDesktop } from '../../../../tools/rig/desktop.mjs'

const here = path.dirname(fileURLToPath(import.meta.url))
const [outputArg, evidenceArg, dependenciesArg, ...rest] = process.argv.slice(2)
if (!outputArg || !evidenceArg || !dependenciesArg) throw new Error('Supply build-output, evidence and the dependency root')
const flag = (name, fallback) => { const i = rest.indexOf('--' + name); return i >= 0 ? rest[i + 1] : fallback }
const output = path.resolve(outputArg), evidence = path.resolve(evidenceArg), dependencies = path.resolve(dependenciesArg)
mkdirSync(output, { recursive: true }); mkdirSync(evidence, { recursive: true })
const esbuild = createRequire(path.join(dependencies, '../package.json'))('esbuild')
await esbuild.build({ entryPoints: [path.join(here, 'desk-redraw-probe.tsx')], outfile: path.join(output, 'probe.js'),
  nodePaths: [dependencies], bundle: true, minify: true, platform: 'browser', format: 'iife', jsx: 'automatic', logLevel: 'warning',
  loader: { '.woff2': 'dataurl', '.woff': 'dataurl', '.ttf': 'dataurl', '.png': 'dataurl', '.svg': 'dataurl' },
  define: { 'process.env.NODE_ENV': '"production"' } })
esbuild.stop()
let componentCss = ''
try { componentCss = readFileSync(path.join(output, 'probe.css'), 'utf8') } catch { /* no component imported a sheet */ }
const css = readFileSync(path.join(here, '../src/styles.css'), 'utf8') + '\n' + componentCss

const T0 = Date.parse('2026-12-09T08:00:00Z')
const stamp = i => new Date(T0 + i * 60e3).toISOString()
const synthetic = i => ({ role: 'assistant', seq: i + 1, event_id: `e${i + 1}`, row_id: 'r' + i, ts: stamp(i),
  text: `Step ${i}: the batch is in, see @ticket:mine/item-${i % 40} and @agent-${i % 12}.\n\n- **214 rows**\n- \`step ${i}\` done`,
  tools: Array.from({ length: 3 }, (_, k) => ({ id: `t${i}-${k}`, name: 'Bash', arg: `npm run check ${k}`, started_at: stamp(i), ended_at: stamp(i), result: 'ok', result_lines: 1, output_tokens: 12 })) })
const base = process.env.DESK_REAL
  ? readFileSync(process.env.DESK_REAL, 'utf8').split('\n').filter(Boolean).map(l => JSON.parse(l)).sort((a, b) => a.seq - b.seq)
  : Array.from({ length: 900 }, (_, i) => synthetic(i))
const text = JSON.stringify(base)
const agents = process.env.DESK_REAL ? [...new Set([...text.matchAll(/@([a-z][a-z0-9-]{3,40})/g)].map(m => m[1]))].slice(0, 60)
  : Array.from({ length: 12 }, (_, i) => 'agent-' + i)
let arrived = 0
const requests = {}
const all = () => {
  const last = base.at(-1).seq
  return [...base, ...Array.from({ length: arrived }, (_, i) => ({ role: 'assistant', seq: last + 1 + i, event_id: `e${last + 1 + i}`, row_id: 'new' + i, ts: new Date().toISOString(), text: `New row ${i}.` }))]
}
const server = createServer(async (req, res) => {
  const url = new URL(req.url, 'http://x')
  const send = (body, type = 'application/json', status = 200) => { res.writeHead(status, { 'Content-Type': type, 'Cache-Control': 'no-store' }); res.end(typeof body === 'string' || Buffer.isBuffer(body) ? body : JSON.stringify(body)) }
  if (url.pathname === '/') return send('<!doctype html><meta charset="utf-8"><title>desk redraw</title><link rel="stylesheet" href="/probe.css"><div id="root"></div><script src="/probe.js"></script>', 'text/html')
  if (url.pathname === '/probe.js') return send(readFileSync(path.join(output, 'probe.js')), 'text/javascript')
  if (url.pathname === '/probe.css') return send(css, 'text/css')
  if (url.pathname === '/control/arrive') { arrived++; return send({ arrived }) }
  if (req.method !== 'GET') { for await (const _ of req) { /* drain */ } }
  if (!url.pathname.startsWith('/api/')) return send('not found', 'text/plain', 404)
  const p = url.pathname.replace(/^\/api\/orgs\/mine/, '')
  requests[p.replace(/\/nodes\/[^/]+/, '')] = (requests[p.replace(/\/nodes\/[^/]+/, '')] ?? 0) + 1
  if (p === '/work-item-references') return send({ references: (url.searchParams.get('names') ?? '').split(',').filter(Boolean)
    .map(slug => ({ slug, title: 'Ticket ' + slug.replace(/-/g, ' '), status: 'in_progress', kind: 'code', rev: Date.now() })) })
  if (/^\/nodes\/[^/]+\/chat$/.test(p)) {
    const rows = all(), newest = rows.at(-1).seq
    const last = Number(url.searchParams.get('last')) || 8, before = url.searchParams.get('before'), after = url.searchParams.get('after')
    const common = { busy: false, queued: 0, responding: false, last_error: null, occupancy: 1000, live: [], draft_epoch: 'boot0:0', mail_pending: 0,
      pending_mail: [], windowed: true, conversation_id: 'a1' }
    if (after && !before) return send({ ...common, messages: rows.filter(r => r.seq > Number(after.split(':')[1])), message_updates: [], incremental: true,
      has_older: false, before: null, after: `${rows.length}:${newest}` })
    const available = before ? rows.filter(r => r.seq < Number(before)) : rows
    const messages = available.slice(-last), older = available.length > messages.length
    return send({ ...common, messages, has_older: older, before: older ? String(messages[0].seq) : null, ...(before ? {} : { after: `${rows.length}:${newest}` }) })
  }
  return send({ ok: true })
})
await new Promise(resolve => server.listen(0, '127.0.0.1', resolve))
const events = flag('events', 'ticket,tokens,row,refresh,tree,think').split(',')
let r
try {
  r = await runDesktop({ dir: evidence, url: `http://127.0.0.1:${server.address().port}`, token: '', org: '', run: { ui: 'desk-redraw-probe' } },
    path.join(here, 'desk-redraw-proof.cjs'), { out: path.join(evidence, 'run'), timeout: 600000, preset: '1300x820', electron: path.join(dependencies, 'electron/dist/electron.exe'),
      args: { events, rows: Number(flag('rows', '400')), times: Number(flag('times', '5')), agents: agents.join(',') } })
} finally { server.close() }
writeFileSync(path.join(evidence, 'desk-redraw.json'), JSON.stringify({ requests, session: r.session, guards: r.guards, error: r.error, value: r.value }, null, 2))
if (!r.ok) { console.log('PROBLEM the walk did not finish: ' + String(r.error).slice(0, 600)); process.exit(1) }
const v = r.value, mid = a => a.slice().sort((x, y) => x - y)[a.length >> 1]
console.log(`session ${r.session.electron}, muted ${r.guards?.muted}, rows ${v.filled} -> ${v.rowsAfter}, elements ${v.dom}, page errors ${v.errors.length}`)
for (const [name, runs] of Object.entries(v.events)) {
  console.log(`${name.padEnd(8)} blocked median ${String(mid(runs.map(x => x.blocked))).padStart(5)} ms, longest task ${String(Math.max(...runs.map(x => x.longest))).padStart(5)} ms, longest frame ${String(Math.max(...runs.map(x => x.gap))).padStart(5)} ms`)
}
