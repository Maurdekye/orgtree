// Captures forwarding in the user's chats (USER 2026-11-29 mb59e62f8fe56; rulings m350d24bf7543) in the rig's
// guarded offscreen Electron (muted, off the real clipboard): a bubble's menu and hover actions, the selection
// bar, the Forward to sweep, and the forwarded card in the chat it went to and in the classic mailbox.
// dm-forward-visual.cjs walks the page; --expect checks what it measured.
//
//   node dm-forward-visual.mjs <build-output> <evidence> <node_modules> [--expect]
//
// Launch it from a Session 0 turn, the whole command (bundling included) under tests/joblimit.ps1 and a
// @build-slot permit. Everything the page asks goes to the fake engine below: a synthetic organization, no real
// mail or names. It answers a forward as the engine does (engine domain/forward.rs): the sent mail's `forward`
// from its own rows, never from what the page said.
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
const reacts = Object.keys(built.metafile.inputs).filter(f => /node_modules[\\/]react[\\/]index\.js$/.test(f))
assert.equal(reacts.length, 1, `one React root in the bundle: ${JSON.stringify(reacts)}`)
let componentCss = ''
try { componentCss = readFileSync(path.join(output, 'probe.css'), 'utf8') } catch { /* no component imported a sheet */ }
const css = readFileSync(path.join(here, '../src/styles.css'), 'utf8') + '\n' + componentCss
  + '\n.dm-probe-bar{position:fixed;top:8px;left:12px;z-index:5;display:flex;align-items:center;gap:10px;font-size:12px}\n'
assert.match(css, /\.dm-selbar/, 'the chat sheet is in the page')
assert.match(css, /\.mail-forward/, 'and the forwarded card\'s rules')

// ------------------------------------------------------------ the fake engine
const now = Date.now(), M = 60e3, H = 60 * M, D = 24 * H
const ago = ms => new Date(now - ms).toISOString()
const USER = '@user'
const grant = grantee => ({ grantee, grantor: USER, granted_at: ago(9 * D), reason: '' })
const mail = (id, from, when, body, extra = {}) => ({ id, from, at: ago(when), kind: 'message', body, ...extra })
const sent = (id, to, when, body, extra = {}) => ({ id, from: USER, to, at: ago(when), kind: 'message', body, ...extra })
const world = {
  audiences: [grant('worker'), grant('solo'), grant('crew')],
  delivered: [
    mail('w1', 'worker', 27 * H, 'The export finished: **214 rows**, 3 of them flagged.\n\n- 2 duplicates\n- 1 with an empty date\n\nIt is tracked in @ticket:mine/fix-export-title.'),
    mail('w4', 'worker', 90 * M, 'The summary and the chart are attached.', { attachments: [
      { name: 'summary.pdf', path: 'outbox/summary.pdf', bytes: 48211 }, { name: 'chart.png', path: 'outbox/chart.png', bytes: 1532 }] }),
    mail('w5', 'worker', 85 * M, 'One open point: the **beta** list has 3 addresses that bounced.'),
    mail('so1', 'solo', 25 * H, 'The import is at 80%. Two files need a second pass.'),
  ],
  pending: [],
  sent: [sent('s1', 'worker', 26.9 * H, 'Thanks. Send me the summary when the review is done.')],
}
/** a file of a message that is no longer on disk: the check names it, the forward goes without it */
const GONE = { w4: 'summary.pdf' }
const everyMail = () => [...world.delivered, ...world.pending, ...world.sent]
const calls = []
const PNG = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAYAAABytg0kAAAAFElEQVR4nGNkYGD4z8DAwMAEYoAAAA0DAQGd2HvOAAAAAElFTkSuQmCC', 'base64')
const html = `<!doctype html><meta charset="utf-8"><title>dm forward probe</title><link rel="stylesheet" href="/probe.css">`
  + `<div id="root"></div><script>window.__dmAt=${JSON.stringify(ago(30 * M))}</script><script src="/probe.js"></script>`
let seq = 0
/** what one identity forwards as, from this engine's own rows: `[item, its files]` */
const forwardedOf = (f) => {
  if (f.kind === 'ask') return [{ id: `ask:${f.id}`, box: 'user', from: 'lead', to: USER, at: ago(30 * M), kind: 'question', label: 'Question',
    text: 'Channel: Which channel should the **4.7.0** build go to first?\n- Alpha: this computer only\n- Beta: everyone who opted in\n\nNotes: Anything the release notes must mention?',
    refs: ['@ticket:mine/fix-export-title'] }, []]
  const m = everyMail().find(x => x.id === f.id)
  if (!m) return null
  return [{ id: m.id, box: 'user', from: m.from, to: m.to ?? USER, at: m.at, kind: m.kind, text: m.body }, m.attachments ?? []]
}
const server = createServer(async (req, res) => {
  const url = new URL(req.url, 'http://x')
  const send = (body, type = 'application/json', status = 200) => { res.writeHead(status, { 'Content-Type': type }); res.end(typeof body === 'string' || Buffer.isBuffer(body) ? body : JSON.stringify(body)) }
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
  if (p === '/audiences') return send(req.method === 'POST' ? { ok: true } : { audiences: world.audiences, requests: [] })
  if (p === '/inbox/read') return send({ read: 0 })
  const message = p.match(/^\/nodes\/([^/]+)\/message$/)
  if (message && req.method === 'POST') {
    const to = decodeURIComponent(message[1])
    if (!Array.isArray(body.forward) || !body.forward.length) {
      const id = `sent-${++seq}`
      world.sent.push({ id, from: USER, to, at: new Date().toISOString(), kind: 'message', body: body.text, notice: !!body.notice })
      return send({ accepted: true, id, ref: `@mail:${id}` })
    }
    const loaded = body.forward.map(forwardedOf)
    if (loaded.some(x => !x)) return send({ detail: 'the message is not in your mailbox any more; nothing was forwarded' }, 'application/json', 404)
    if (body.forward_check) {
      return send({ accepted: false, check: true, forward: { items: loaded.map(([it, files]) => ({ id: it.id, from: it.from, to: it.to, at: it.at, kind: it.kind,
        text_bytes: it.text.length, files: files.map(a => ({ name: a.name, bytes: a.bytes, present: GONE[it.id] !== a.name })) })) } })
    }
    const id = `fwd-${++seq}`
    const attachments = [], missing = []
    const items = loaded.map(([it, files], index) => {
      const names = [], gone = []
      for (const a of files) {
        if (GONE[it.id] === a.name) { gone.push(a.name); missing.push({ name: a.name, of: it.id }); continue }
        names.push(a.name); attachments.push({ ...a, forward: index })
      }
      return { ...it, files: names.length, ...(names.length ? { names } : {}), ...(gone.length ? { missing: gone } : {}) }
    })
    world.sent.push({ id, from: USER, to, at: new Date().toISOString(), kind: 'message', notice: !!body.notice, attachments,
      // the body is what the receiving agent reads (the engine's frame): the page must never show it
      body: `[FORWARDED BY THE USER — ${items.length} message(s), quoted below with "> ". AGENT FRAME, NOT FOR THE USER'S EYES]\n> ...\n[END OF FORWARDED MESSAGES]\n${body.text || '(The user added no note.)'}`,
      forward: { note: body.text ?? '', items } })
    return send({ accepted: true, id, ref: `@mail:${id}`, forwarded: items.length, missing })
  }
  if (/^\/nodes\/[^/]+\/batch$/.test(p)) return send({ resolved: 'ok' })
  if (/^\/nodes\/[^/]+\/file$/.test(p)) return /\.png$/.test(url.searchParams.get('path') ?? '') ? send(PNG, 'image/png') : send('synthetic file', 'application/octet-stream')
  if (/\/transfers$/.test(p)) return send({ transfers: [], next_cursor: null })
  if (p.startsWith('/mail/user/')) { const found = everyMail().find(m => m.id === decodeURIComponent(p.slice('/mail/user/'.length))) ?? null; return send({ found: !!found, mail: found }) }
  if (p === '/inbox') return send({ pending: world.pending, delivered: world.delivered, sent: world.sent, next_cursor: null })
  if (p === '/work-item-references') {
    const names = (url.searchParams.get('names') ?? '').split(',').filter(Boolean)
    return send({ references: names.filter(n => n === 'fix-export-title').map(n => ({ slug: n, title: 'Fix the export title', status: 'in_progress', rev: 1 })) })
  }
  return send({})
})
await new Promise(resolve => server.listen(0, '127.0.0.1', resolve))
let result
try {
  result = await runDesktop({ dir: evidence, url: `http://127.0.0.1:${server.address().port}`, token: '', org: '', run: { ui: 'dm-forward-probe' } },
    path.join(here, 'dm-forward-visual.cjs'), { out: path.join(evidence, 'desktop'), timeout: 300000,
      electron: path.join(dependencies, 'electron/dist/electron.exe') })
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
  eq(errors, [], 'no page error')
  // 1. the bubble's menu and hover actions
  eq(v.menu.slice(0, 3), ['Reply', 'Forward…', 'Select'], 'Forward… and Select after Reply')
  eq(v.hover, ['Reply', 'Forward', 'Copy message text'], 'beside the bubble: Reply, Forward, Copy')
  // 2. the selection bar
  eq(v.bar.count, '2 selected')
  eq(v.bar.hint, 'Ctrl+click adds or removes a message')
  eq(v.bar.buttons, ['Reply', 'Forward', 'Clear selection'])
  eq(v.bar.selected, ['w1', 'w4'])
  ok(v.bar.box.y + v.bar.box.h <= v.bar.compose.y + 1, 'the bar is over the message box')
  ok(v.bar.box.w <= 880 && v.bar.box.x >= v.bar.timeline.x, 'and no wider than the messages')
  ok(v.bar.tint !== v.bar.plain, 'a selected message is tinted')
  // 3. Forward to
  eq(v.sweep.label, 'Forward to')
  // (the list column has a 1px edge on its right, which the sweep leaves in view)
  ok(v.sweep.box.x === v.sweep.list.x && Math.abs(v.sweep.box.w - v.sweep.list.w) <= 1 && v.sweep.box.h === v.sweep.list.h, 'the sweep covers the chat list and nothing else')
  eq(v.sweep.picked, ['helper', 'solo'])
  eq(v.sweep.nopick, ['worker'], 'the chat the messages are in cannot be picked')
  ok(v.sweep.check.width > 0 && v.sweep.check.color !== 'rgba(0, 0, 0, 0)', 'a picked row wears its check')
  ok(/^2 messages · worker: The export finished: 214 rows, 3 of them flagged\./.test(v.sweep.what), `what is forwarded is said: ${v.sweep.what}`)
  eq(v.sweep.warn, '1 file is no longer available and will not be forwarded: summary.pdf')
  eq(v.sweep.send, { text: 'Forward to 2 chats', disabled: false })
  ok(v.sweep.foot.y + v.sweep.foot.h <= v.sweep.box.y + v.sweep.box.h + 1 && v.sweep.foot.y > v.sweep.tray.y, 'the foot stays under the list, inside the sweep')
  ok(v.sweep.note.w >= v.sweep.foot.w - 16 && v.sweep.sendBox.x + v.sweep.sendBox.w <= v.sweep.box.x + v.sweep.box.w, 'the note takes the width of the column and Send fits in it')
  ok(v.sweep.sendBox.y >= v.sweep.note.y + v.sweep.note.h, 'Send is under the note')
  // the engine was asked first, then one message per chat, by identity only
  const posts = calls.filter(c => c.method === 'POST' && /\/message$/.test(c.path))
  const ids = [{ kind: 'mail', id: 'w1' }, { kind: 'mail', id: 'w4' }]
  eq(posts.slice(0, 3).map(c => [c.path.replace(/^.*\/nodes\//, ''), c.body]), [
    ['lead/message', { text: '', forward: ids, forward_check: true }],
    // in the order the chats were picked
    ['solo/message', { text: 'Both of these are for the release notes.', forward: ids, surface: 'dm' }],
    ['helper/message', { text: 'Both of these are for the release notes.', forward: ids, surface: 'dm' }],
  ])
  // the first line is the press on the chat the messages are in: it says why it is not a place to forward them to
  eq(v.sent.toasts, ['the messages are already in this chat', 'forwarded 2 messages to 2 of 2 chats', 'not forwarded, no longer available: summary.pdf'])
  eq(v.sent.sweep, false, 'the sweep went back')
  eq(v.sent.selected, 0, 'and what was forwarded is no longer selected')
  // the rows are New chat's, row for row (USER 2026-11-30 mfad42ee7fd6e)
  const byId = (rows) => Object.fromEntries(rows.map(r => [r.id, r.h]))
  const nc = byId(v.newchatRows), fw = byId(v.forwardRows)
  ok(Object.keys(nc).length >= 3, 'POSITIVE CONTROL: New chat\'s rows were measured')
  for (const id of Object.keys(nc)) if (id in fw) ok(Math.abs(nc[id] - fw[id]) <= 0.5, `${id}: Forward to's row is New chat's height (${fw[id]} vs ${nc[id]})`)
  // the chat it went to opens, at the forward (USER 2026-11-30 m3651f9ed3a31)
  eq(v.jump.peer, 'solo', 'the first chat picked opens')
  eq(v.jump.flashed, [true], 'with the forward shown')
  // 4. the forwarded card, in the chat it went to
  for (const where of ['chat', 'light']) {
    const c = v.card[where]
    eq(c.label, 'Forwarded')
    eq(c.heads.length, 2, 'one card per forwarded message')
    ok(c.heads.every(h => /^Forwarded from/.test(h.text) && h.sender === 'worker' && h.time), 'each says who wrote it and when')
    eq(c.strong, '214 rows', 'the text is drawn as a message\'s text is')
    ok(c.ticket, 'the ticket it names is a live chip')
    eq(c.files, [[], ['chart.png']], 'a file is in its message\'s card')
    eq(c.missing, 'summary.pdf was no longer available and was not forwarded.')
    eq(c.note, 'Both of these are for the release notes.')
    ok(!/AGENT FRAME|FORWARDED BY THE USER|END OF FORWARDED/.test(c.all), 'the frame the agent reads is never drawn')
    ok(c.cards.every(b => b.x >= c.bubble.x && b.x + b.w <= c.bubble.x + c.bubble.w + 1), 'the cards stay inside the bubble')
    eq(c.row, 'You: Both of these are for the release notes.')
  }
  ok(v.card.chat.frame !== v.card.light.frame, 'the card follows the theme')
  // 5. a question's menu, and what it forwards as
  eq(v.ask.menu, ['Forward…', 'Select'])
  eq(v.ask.forward, [{ kind: 'ask', id: 'ask-1' }])
  eq(v.ask.what, 'lead: Which channel should the 4.7.0 build go to first?')
  // 6. the classic mailbox draws the same card
  eq(v.classic.heads, 2)
  eq(v.classic.note, 'Both of these are for the release notes.')
  ok(!/AGENT FRAME|FORWARDED BY THE USER/.test(v.classic.all), 'nor there')
  ok(/^Both of these are for the release notes\./.test(v.classic.row) || /Both of these/.test(v.classic.row), 'its list row says the note')
  eq(v.shots.length, 10)
}
console.log(JSON.stringify({ ok: true, expect: flag === '--expect', checked, shots: result.shots?.length, session: result.session, guards: result.guards, out: evidence }))
