// Captures sketches in the user's chats panel (docs/sketches.md; docket orgtree-chats-panel-sketch-paperclip-fold-out-sk)
// in the rig's guarded offscreen Electron (muted, off the real clipboard): the page is dm-panel-probe.tsx (the panel
// exactly as the shell mounts it) over a synthetic organization, walked by sketch-visual.cjs, and checked with
// --expect.
//
//   node sketch-visual.mjs <build-output> <evidence> <node_modules> [--expect]
//   node sketch-visual.mjs <build-output> <evidence> <node_modules> --textsize
//     instead walks sketch-textsize.cjs at device scale 1 (Text size: new texts, a text resized in place, Undo/Redo)
//   node sketch-visual.mjs <build-output> <evidence> <node_modules> --wysiwyg
//     instead walks sketch-wysiwyg.cjs at device scale 1 and 2 (typed labels are WYSIWYG, Undo/Redo look
//     disabled; user 2026-12-07) and fails unless every check of both runs passed.
//
// Launch it from a Session 0 turn, the whole command (bundling included) under tests/joblimit.ps1 and a @build-slot
// permit. Every request goes to the fake engine below: worker's chat holds a picture, a sketch made in Hubchat and two
// crafted PNGs (a 65535 px page, a 300 KB keyword); uploads are kept in memory and served back. No real mail or names.
delete process.env.ELECTRON_RUN_AS_NODE
import { createRequire } from 'node:module'
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { createServer } from 'node:http'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { deflateSync } from 'node:zlib'
import assert from 'node:assert/strict'
import { runDesktop } from '../../../../tools/rig/desktop.mjs'

const here = path.dirname(fileURLToPath(import.meta.url))
const [outputArg, evidenceArg, dependenciesArg, flag] = process.argv.slice(2)
if (!outputArg || !evidenceArg || !dependenciesArg) throw new Error('Supply build-output, evidence and the real dependency root (a node_modules folder)')
const output = path.resolve(outputArg), evidence = path.resolve(evidenceArg), dependencies = path.resolve(dependenciesArg)
const require = createRequire(path.join(dependencies, '../package.json'))
const esbuild = require('esbuild')
mkdirSync(output, { recursive: true }); mkdirSync(evidence, { recursive: true })
const built = await esbuild.build({ entryPoints: [path.join(here, 'dm-panel-probe.tsx')], outfile: path.join(output, 'probe.js'),
  nodePaths: [dependencies], bundle: true, platform: 'browser', format: 'iife', jsx: 'automatic', logLevel: 'warning',
  metafile: true, loader: { '.woff2': 'dataurl', '.woff': 'dataurl', '.ttf': 'dataurl', '.png': 'dataurl', '.svg': 'dataurl' },
  define: { 'process.env.NODE_ENV': '"production"' } })
esbuild.stop()
// one React in the bundle, or the page mounts nothing (the C capture collision)
const reacts = Object.keys(built.metafile.inputs).map(f => f.split(String.fromCharCode(92)).join('/')).filter(f => f.endsWith('node_modules/react/index.js'))
assert.equal(reacts.length, 1, `one React root in the bundle: ${JSON.stringify(reacts)}`)
let componentCss = ''
try { componentCss = readFileSync(path.join(output, 'probe.css'), 'utf8') } catch { /* no component imported a sheet */ }
const css = readFileSync(path.join(here, '../src/styles.css'), 'utf8') + '\n' + componentCss
  + '\n.dm-probe-bar{position:fixed;top:8px;left:12px;z-index:5;display:flex;align-items:center;gap:10px;font-size:12px}\n'
assert.match(css, /\.sk-modal/, 'the sketch sheet\'s styles are in the page')

// ------------------------------------------------------------ synthetic PNGs
const crcOf = (b) => { let c = ~0; for (const x of b) { c ^= x; for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1 } return ~c >>> 0 }
const chunk = (type, data) => {
  const len = Buffer.alloc(4); len.writeUInt32BE(data.length)
  const td = Buffer.concat([Buffer.from(type, 'latin1'), data]), crc = Buffer.alloc(4); crc.writeUInt32BE(crcOf(td))
  return Buffer.concat([len, td, crc])
}
/** an RGB PNG of w x h whose pixel colour is paint(x, y) -> [r, g, b] */
function png(w, h, paint) {
  const raw = Buffer.alloc((w * 3 + 1) * h)
  for (let y = 0; y < h; y++) {
    raw[y * (w * 3 + 1)] = 0
    for (let x = 0; x < w; x++) { const [r, g, b] = paint(x, y), at = y * (w * 3 + 1) + 1 + x * 3; raw[at] = r; raw[at + 1] = g; raw[at + 2] = b }
  }
  const ihdr = Buffer.alloc(13); ihdr.writeUInt32BE(w, 0); ihdr.writeUInt32BE(h, 4); ihdr[8] = 8; ihdr[9] = 2
  return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk('IHDR', ihdr), chunk('IDAT', deflateSync(raw)), chunk('IEND', Buffer.alloc(0))])
}
/** the png with a tEXt chunk key=text right after its header (a sketch's shapes ride there) */
const withText = (p, key, text) => Buffer.concat([p.subarray(0, 33), chunk('tEXt', Buffer.concat([Buffer.from(key, 'latin1'), Buffer.from([0]), Buffer.from(text, 'latin1')])), p.subarray(33)])
// a login screen: a gradient, a white card, two fields and a button
const inside = (x, y, x0, y0, x1, y1) => x >= x0 && x < x1 && y >= y0 && y < y1
const PHOTO = png(800, 500, (x, y) => {
  if (inside(x, y, 300, 150, 500, 190) || inside(x, y, 300, 210, 500, 250)) return inside(x, y, 302, 152, 498, 188) || inside(x, y, 302, 212, 498, 248) ? [255, 255, 255] : [190, 190, 210]
  if (inside(x, y, 300, 280, 400, 312)) return [150, 160, 180]
  if (inside(x, y, 270, 90, 530, 360)) return [255, 255, 255]
  return [60 + Math.round(x / 8), 70 + Math.round(y / 10), 150 + Math.round((x + y) / 20)]
})
// a sketch made in Hubchat: its shapes in the hubchat-sketch chunk (its pixels: a page with a green box)
const DOC = { v: 1, w: 1600, h: 1200, over: false, strokes: [
  { tool: 'box', color: '#1a9c46', width: 7, pts: [{ x: 260, y: 260 }, { x: 1160, y: 780 }] },
  { tool: 'pin', color: '#e5322d', width: 7, pts: [{ x: 420, y: 360 }], n: 1, text: 'make this bigger' },
  { tool: 'pin', color: '#e5322d', width: 7, pts: [{ x: 820, y: 640 }], n: 2, text: 'wrong colour' },
] }
const SKETCH = withText(png(400, 300, (x, y) => (inside(x, y, 65, 65, 290, 195) && !inside(x, y, 67, 67, 288, 193) ? [26, 156, 70] : [255, 255, 255])), 'hubchat-sketch', JSON.stringify(DOC))
const BOMB = withText(png(200, 150, () => [240, 240, 240]), 'hubchat-sketch', JSON.stringify({ ...DOC, w: 65535, h: 65535 }))
const LONGKEY = withText(png(200, 150, () => [230, 236, 245]), 'k'.repeat(300_000), '{}')
const FILES = { 'outbox/login-screen.png': PHOTO, 'outbox/sketch-20261206-140210.png': SKETCH,
  'outbox/sketch-20261206-150000.png': BOMB, 'outbox/sketch-20261206-150100.png': LONGKEY }

// ------------------------------------------------------------ the fake engine
const now = Date.now(), M = 60e3
const ago = ms => new Date(now - ms).toISOString()
const USER = '@user'
const grant = grantee => ({ grantee, grantor: USER, granted_at: ago(9 * 24 * 60 * M), reason: '' })
const file = (p) => ({ name: p.split('/').pop(), path: p, bytes: FILES[p].length })
const mail = (id, when, body, files = []) => ({ id, from: 'worker', at: ago(when), kind: 'message', body, attachments: files.map(file) })
const world = {
  audiences: [grant('worker')], requests: [], delivered: [], sent: [],
  pending: [
    mail('p1', 30 * M, 'Here is the login screen as it is now.', ['outbox/login-screen.png']),
    mail('p2', 25 * M, 'And my first idea, as a sketch:', ['outbox/sketch-20261206-140210.png']),
    mail('p3', 20 * M, 'Two exports that came out odd:', ['outbox/sketch-20261206-150000.png', 'outbox/sketch-20261206-150100.png']),
  ],
}
const uploads = new Map()
const calls = []
const html = `<!doctype html><meta charset="utf-8"><title>sketch probe</title><link rel="stylesheet" href="/probe.css">`
  + `<div id="root"></div><script>window.__dmAt=${JSON.stringify(ago(30 * M))}</script><script src="/probe.js"></script>`
let seq = 0
const server = createServer(async (req, res) => {
  const url = new URL(req.url, 'http://x')
  const send = (body, type = 'application/json', status = 200) => { res.writeHead(status, { 'Content-Type': type }); res.end(typeof body === 'string' || Buffer.isBuffer(body) ? body : JSON.stringify(body)) }
  if (url.pathname === '/') return send(html, 'text/html')
  if (url.pathname === '/probe.js') return send(readFileSync(path.join(output, 'probe.js')), 'text/javascript')
  if (url.pathname === '/probe.css') return send(css, 'text/css')
  if (url.pathname === '/__calls') return send(calls)
  if (url.pathname === '/__state') return send({ unread: world.pending.length, granted: world.audiences.map(g => g.grantee) })
  if (!url.pathname.startsWith('/api/')) return send('not found', 'text/plain', 404)
  const p = url.pathname.replace(/^\/api\/orgs\/mine/, '')
  const up = p.match(/^\/nodes\/([^/]+)\/upload$/)
  if (up && req.method === 'POST') {
    const chunks = []
    for await (const c of req) chunks.push(c)
    const bytes = Buffer.concat(chunks), name = url.searchParams.get('name') ?? 'file', where = `uploads/${++seq}-${name}`
    uploads.set(where, bytes)
    calls.push({ method: 'POST', path: url.pathname, name, bytes: bytes.length, sketch: bytes.includes(Buffer.from('hubchat-sketch')) })
    return send({ path: where, bytes: bytes.length })
  }
  let body = null
  if (req.method !== 'GET') {
    const chunks = []
    for await (const c of req) chunks.push(c)
    const text = Buffer.concat(chunks).toString('utf8')
    try { body = text ? JSON.parse(text) : null } catch { body = { raw: text.length } }
    calls.push({ method: req.method, path: url.pathname, body })
  }
  if (!url.pathname.startsWith('/api/orgs/mine')) return send({})
  if (p === '/audiences') return send({ audiences: world.audiences, requests: world.requests })
  if (p === '/inbox/read') {
    const read = world.pending.filter(m => body.ids.includes(m.id))
    world.pending = world.pending.filter(m => !body.ids.includes(m.id)); world.delivered.push(...read)
    return send({ read: read.length })
  }
  const message = p.match(/^\/nodes\/([^/]+)\/message$/)
  if (message && req.method === 'POST') {
    const id = `sent-${++seq}`
    world.sent.push({ id, from: USER, to: decodeURIComponent(message[1]), at: new Date().toISOString(), kind: 'message', body: body.text,
      attachments: (body.attachments ?? []).map(a => ({ name: String(a).split('/').pop(), path: a, bytes: uploads.get(a)?.length ?? 0 })) })
    return send({ accepted: true, id, ref: `@mail:${id}` })
  }
  if (/^\/nodes\/[^/]+\/file$/.test(p)) {
    const want = url.searchParams.get('path') ?? ''
    const bytes = FILES[want] ?? uploads.get(want)
    return bytes ? send(bytes, 'image/png') : send('not found', 'text/plain', 404)
  }
  if (/\/transfers$/.test(p)) return send({ transfers: [], next_cursor: null })
  if (p === '/inbox') return send({ pending: world.pending, delivered: world.delivered, sent: world.sent, next_cursor: null })
  return send({})
})
await new Promise(resolve => server.listen(0, '127.0.0.1', resolve))
if (flag === '--wysiwyg' || flag === '--textsize') {
  const ts = flag === '--textsize'
  const runs = []
  try {
    for (const scale of ts ? [1] : [1, 2]) {
      const r = await runDesktop({ dir: evidence, url: `http://127.0.0.1:${server.address().port}`, token: '', org: '', run: { ui: 'sketch-probe' } },
        path.join(here, ts ? 'sketch-textsize.cjs' : 'sketch-wysiwyg.cjs'), { out: path.join(evidence, `${ts ? 'textsize' : 'wysiwyg'}-${scale}x`), timeout: 300000, args: { scale },
          electron: path.join(dependencies, 'electron/dist/electron.exe') })
      runs.push(r)
    }
  } finally { server.close() }
  writeFileSync(path.join(evidence, 'result.json'), JSON.stringify(runs, null, 2))
  const failed = runs.flatMap(r => !r.ok ? [`scale run: ${r.error}`] : Object.entries(r.value.cases).flatMap(([k, c]) =>
    c.checks.filter(x => !x.ok).map(x => `${r.value.scale}x ${k}: ${x.name} ${JSON.stringify(x.detail ?? '')}`)))
  const guarded = runs.every(r => r.session?.electron === 0 && r.guards?.muted === true && r.guards?.clipboardStub === true && r.guards?.clipboardPermissions === 'denied')
  if (!guarded) failed.push('not Session 0, or not muted and off the clipboard: ' + JSON.stringify(runs.map(r => [r.session, r.guards])))
  const passed = runs.length === (ts ? 1 : 2) && runs.every(r => r.ok && r.value.passed) && failed.length === 0
  console.log(JSON.stringify({ ok: passed, out: evidence, failed }))
  process.exit(passed ? 0 : 1)
}
let result
try {
  result = await runDesktop({ dir: evidence, url: `http://127.0.0.1:${server.address().port}`, token: '', org: '', run: { ui: 'sketch-probe' } },
    path.join(here, 'sketch-visual.cjs'), { out: path.join(evidence, 'desktop'), timeout: 300000,
      electron: path.join(dependencies, 'electron/dist/electron.exe') })
} finally { server.close() }
result.engineCalls = calls
writeFileSync(path.join(evidence, 'result.json'), JSON.stringify(result, null, 2))
if (!result.ok) { console.log(JSON.stringify({ ok: false, error: result.error, out: evidence })); process.exit(1) }

// (and Chromium's hint about the walk's own pixel reads, sketch-visual.cjs `pixel`: the harness's getImageData, not the app's)
const errors = result.consoleErrors.filter(e => !/Electron Security Warning/.test(e) && !/^Canvas2D: Multiple readback operations using getImageData/.test(e))
const checked = []
if (flag === '--expect') {
  const v = result.value
  const ups = calls.filter(c => c.path.endsWith('/upload'))
  assert.equal(result.session.electron, 0, 'the window ran in Session 0')
  assert.equal(result.guards.muted, true); assert.equal(result.guards.clipboardStub, true); assert.equal(result.guards.clipboardPermissions, 'denied')
  assert.deepEqual(errors, [], 'no console errors')

  // the menus: never both; crafted PNGs are pictures, and crash nothing
  assert.deepEqual(v.menus.photo.slice(0, 1), ['Sketch on it']); assert.ok(!v.menus.photo.includes('Edit sketch'))
  assert.deepEqual(v.menus.sketch.slice(0, 1), ['Edit sketch']); assert.ok(!v.menus.sketch.includes('Sketch on it'))
  assert.deepEqual(v.menus.bomb.slice(0, 1), ['Sketch on it'], 'a 65535 px page is no sketch'); assert.ok(!v.menus.bomb.includes('Edit sketch'))
  assert.deepEqual(v.menus.longKey.slice(0, 1), ['Sketch on it'], 'a 300 KB keyword is no sketch'); assert.ok(!v.menus.longKey.includes('Edit sketch'))
  assert.equal(v.menus.crashed, false, 'the panel is still there')
  assert.deepEqual(v.viewer, { photo: 'Sketch on it', sketch: 'Edit sketch' }, "the viewer bar offers the same, one of them")
  checked.push('menus', 'crafted pngs')

  // the paperclip folds out; a blank sketch with a box and pins is attached with its pin lines
  assert.deepEqual(v.clip, ['Attach files', 'New Sketch'])
  assert.equal(v.blank.title, 'Sketch')
  assert.deepEqual(v.blank.options.box, { colour: true, width: true }); assert.deepEqual(v.blank.options.pin, { colour: true, width: false })
  assert.deepEqual(v.blank.options.crop, { colour: false, width: false })
  assert.ok(v.blank.pinMoved, `a pin drags to where it is let go: ${JSON.stringify(v.blank.pinPixels)}`)
  assert.ok(v.blank.pinDeleted, 'the × deletes pin 1')
  assert.equal(v.blank.text, '', 'no pin note goes into the message box (user 2026-12-07 ma72307ab8a62)')
  assert.equal(v.blank.thumbs, 1); assert.equal(v.blank.pencil, 'Edit sketch')
  assert.ok(ups[0] && /^sketch-\d{8}-\d{6}\.png$/.test(ups[0].name) && ups[0].sketch, `the sketch went up as a PNG carrying its shapes: ${JSON.stringify(ups[0])}`)
  checked.push('fold-out', 'blank sketch', 'pins', 'attach')

  // the pencil reopens it; Pan/Crop resizes the page and Undo puts it back
  assert.equal(v.reopen.title, 'Edit sketch'); assert.equal(v.reopen.pins, 1)
  assert.ok(v.crop.after < v.crop.before - 50, `the east handle shrank the page: ${JSON.stringify(v.crop)}`)
  assert.equal(v.crop.undone, v.crop.before)
  checked.push('reopen', 'crop')

  // a re-opened sketch's shapes are undo steps (user 2026-12-07 mc8d6a4c101d3): three, then Undo is disabled
  assert.deepEqual(v.undoSteps, { atOpen: true, redoAtOpen: false, presses: DOC.strokes.length, boxGone: true, redoAfter: true }, JSON.stringify(v.undoSteps))
  // Edit sketch on Hubchat's sketch: the text stays as it is (no pin note); it answers that message
  assert.equal(v.editReceived.title, 'Edit sketch')
  assert.equal(v.editReceived.text, v.editReceived.before, JSON.stringify(v.editReceived))
  assert.equal(v.editReceived.replying, true, 'the reply to the sketch\'s message is staged')
  // Sketch on it on the photo: over the picture, named after it, also a reply
  assert.equal(v.onPhoto.title, 'Sketch on it'); assert.ok(v.onPhoto.pageWidth >= 800, JSON.stringify(v.onPhoto))
  assert.ok(ups.some(u => u.name === 'login-screen-sketch.png' && u.sketch), 'the sketch on the photo went up as login-screen-sketch.png')
  checked.push('edit received', 'sketch on photo', 'replies')

  // sent: the agent gets the PNGs (their pin notes ride inside them; the engine tells the agent), no pin lines
  assert.ok(v.sent, 'the message was sent')
  const last = result.engineCalls.filter(c => /\/nodes\/worker\/message$/.test(c.path)).at(-1)
  assert.ok(last && !/\d: /.test(last.body.text ?? ''), JSON.stringify(last?.body))
  assert.ok((last.body.attachments ?? []).filter(a => /sketch.*\.png$/.test(a)).length >= 3, JSON.stringify(last.body.attachments))
  checked.push('sent')
  assert.ok(v.light, 'the sheet was captured in the light theme too')
  // a long sketch name never pushes the size label onto two lines beside the pencil (06/11 captures)
  assert.deepEqual(v.wraps, [], 'caption items other than the name stay on one line')
  // every sent sketch offers Edit sketch, the one drawn over the photo too (it carries the photo)
  assert.ok(v.sentMenus.length >= 3 && v.sentMenus.every(l => l[0] === 'Edit sketch' && !l.includes('Sketch on it')), JSON.stringify(v.sentMenus))
}
console.log(JSON.stringify({ ok: true, out: evidence, checked, shots: result.shots?.map(s => s.name) }))
