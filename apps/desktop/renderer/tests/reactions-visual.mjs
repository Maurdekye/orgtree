// Session 0 muted offscreen Electron visual capture for Phase 3 message reactions & Policies setting.
// Usage:
//   node apps/desktop/renderer/tests/reactions-visual.mjs <build-output> <evidence> <node_modules> [--expect]
// Run from a Session 0 turn under a @build-slot permit and Job containment.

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
const output = path.resolve(outputArg)
const evidence = path.resolve(evidenceArg)
const dependencies = path.resolve(dependenciesArg)
const require = createRequire(path.join(dependencies, '../package.json'))
const esbuild = require('esbuild')

mkdirSync(output, { recursive: true })
mkdirSync(evidence, { recursive: true })

const built = await esbuild.build({
  entryPoints: [path.join(here, 'reactions-visual.tsx')],
  outfile: path.join(output, 'probe.js'),
  nodePaths: [dependencies],
  bundle: true,
  platform: 'browser',
  format: 'iife',
  jsx: 'automatic',
  logLevel: 'warning',
  metafile: true,
  loader: { '.woff2': 'file', '.woff': 'file', '.ttf': 'file', '.png': 'dataurl', '.svg': 'dataurl' },
  define: { 'process.env.NODE_ENV': '"production"' },
})
esbuild.stop()

const reacts = Object.keys(built.metafile.inputs)
  .map(f => f.split(String.fromCharCode(92)).join('/'))
  .filter(f => f.endsWith('node_modules/react/index.js'))
assert.equal(reacts.length, 1, `one React root in the bundle: ${JSON.stringify(reacts)}`)

const css = readFileSync(path.join(output, 'probe.css'), 'utf8')
assert.match(css, /\.react-picker/, 'reactions.css styles are bundled')

// Synthetic fake engine state
const rx = (emoji, by, actor_kind, actor_id, at) => ({ emoji, by, actor_kind, actor_id, at })
const state = {
  reaction_wake: 'first',
  delivered: [
    {
      id: 'm-in-1', from: 'lead', kind: 'message',
      body: 'Rebased the 4.10.0 branch onto `f0e731b` and verified all 11 PG reaction tests pass.',
      at: '2026-12-06T14:00:00Z',
      reactions: [
        rx('👀', 'planner', 'agent', '2', '2026-12-06T14:00:10Z'),
        rx('👍', 'lead', 'agent', '1', '2026-12-06T14:00:15Z'),
        rx('👍', 'user', 'user', '@user', '2026-12-06T14:00:20Z'),
      ],
    },
    {
      id: 'm-sys-1', from: '@system', kind: 'notice', notice: true,
      body: 'Orgtree 4.10.0 engine started in Session 0.',
      at: '2026-12-06T13:50:00Z',
    },
  ],
  sent: [
    {
      id: 'm-out-1', from: '@user', to: 'lead', kind: 'message',
      body: 'Looks great — go ahead with the desktop UI and Session 0 captures.',
      at: '2026-12-06T14:01:00Z',
      delivered: true,
      reactions: [
        rx('✅', 'lead', 'agent', '1', '2026-12-06T14:01:05Z'),
      ],
    },
  ],
  orgEntries: [
    {
      id: 'oi-1', dir: 'in', peer: '@net:alice.3f9c2a',
      body: 'Confirming Mail hub 2.9.0 wire protocol is frozen and ready.',
      at: '2026-12-06T14:02:00Z',
      delivered_to: ['lead', 'planner'],
      reactions: [
        rx('👍', 'planner', 'agent', '2', '2026-12-06T14:02:10Z'),
        rx('👍', '@net:alice.3f9c2a', 'net', '@net:alice.3f9c2a', '2026-12-06T14:02:15Z'),
        rx('👀', 'lead', 'agent', '1', '2026-12-06T14:02:20Z'),
      ],
    },
  ],
}

const calls = []
const fontRequests = []
const FONT_MIME = { '.woff2': 'font/woff2', '.woff': 'font/woff', '.ttf': 'font/ttf' }
const readBody = req => new Promise(resolve => {
  const chunks = []
  req.on('data', c => chunks.push(c))
  req.on('end', () => {
    const raw = Buffer.concat(chunks).toString('utf8')
    try { resolve(raw ? JSON.parse(raw) : null) } catch { resolve(raw) }
  })
})

const html = '<!doctype html><html lang="en"><meta charset="utf-8"><link rel="stylesheet" href="/probe.css"><div id="root"></div><script src="/probe.js"></script></html>'

const server = createServer(async (req, res) => {
  const u = new URL(req.url || '/', 'http://127.0.0.1')
  const pathname = u.pathname
  if (pathname === '/' || pathname === '/index.html') {
    res.writeHead(200, { 'Content-Type': 'text/html; charset=utf-8' })
    res.end(html)
    return
  }
  if (pathname === '/probe.js') {
    res.writeHead(200, { 'Content-Type': 'application/javascript; charset=utf-8' })
    res.end(readFileSync(path.join(output, 'probe.js')))
    return
  }
  if (pathname === '/probe.css') {
    res.writeHead(200, { 'Content-Type': 'text/css; charset=utf-8' })
    res.end(css)
    return
  }
  const ext = path.extname(pathname).toLowerCase()
  if (FONT_MIME[ext] && !pathname.includes('..')) {
    const file = path.join(output, path.basename(pathname))
    try {
      const bytes = readFileSync(file)
      fontRequests.push(path.basename(pathname))
      res.writeHead(200, { 'Content-Type': FONT_MIME[ext] })
      res.end(bytes)
      return
    } catch { /* fall through */ }
  }
  const body = req.method === 'POST' || req.method === 'PUT' ? await readBody(req) : null
  calls.push({ method: req.method, path: pathname, body })

  const json = (code, obj) => {
    res.writeHead(code, { 'Content-Type': 'application/json; charset=utf-8' })
    res.end(JSON.stringify(obj))
  }

  if (pathname === '/api/probe-state') return json(200, { reaction_wake: state.reaction_wake, fontRequests: [...fontRequests] })
  if (pathname === '/api/probe-inject-flags' && req.method === 'POST') {
    if (!state.delivered.some(x => x.id === 'm-flags-1')) {
      state.delivered = [
        ...state.delivered,
        {
          id: 'm-flags-1', from: 'lead', kind: 'message',
          body: 'Flags check: 🇧🇸 🇺🇸 🇨🇶 🏴󠁧󠁢󠁥󠁮󠁧󠁿 · pirate: 🏴‍☠️ 👍',
          at: '2026-12-06T14:06:00Z',
          reactions: [
            rx('🇧🇸', 'planner', 'agent', '2', '2026-12-06T14:06:10Z'),
          ],
        },
      ]
    }
    return json(200, { ok: true })
  }
  if (pathname === '/api/probe-inject-passive' && req.method === 'POST') {
    const m = state.sent.find(x => x.id === 'm-out-1')
    if (m && !m.reactions.some(r => r.emoji === '👀' && r.actor_id === '2')) {
      m.reactions = [...m.reactions, rx('👀', 'planner', 'agent', '2', '2026-12-06T14:05:00Z')]
    }
    return json(200, { ok: true })
  }
  if (pathname === '/api/orgs/acme/inbox') {
    return json(200, { pending: [], delivered: state.delivered, sent: state.sent, next_cursor: null })
  }
  if (pathname === '/api/orgs/acme/org-inbox') {
    return json(200, { entries: state.orgEntries, total: state.orgEntries.length, unread: 0, holders: ['lead'] })
  }
  if (pathname === '/api/orgs/acme/audiences') {
    return json(200, {
      audiences: [{ grantee: 'lead', grantor: '@user', granted_at: '2026-12-06T13:00:00Z', reason: '' }],
      requests: [],
    })
  }
  if (pathname.startsWith('/api/orgs/acme/mail/history')) {
    return json(200, { pending: [], delivered: [], sent: [], has_more: false })
  }
  if (pathname === '/api/orgs/acme/orgmd') return json(200, { content: '# Acme\n' })
  if (pathname.startsWith('/api/orgs/acme/net')) return json(200, { hubs: [], identity: null })
  if (pathname === '/api/mcp-servers') return json(200, { servers: [] })
  if (pathname === '/api/accounts') return json(200, { accounts: [] })

  const rxMatch = pathname.match(/^\/api\/orgs\/acme\/mail\/([^/]+)\/reactions$/)
  if (rxMatch && req.method === 'POST') {
    const id = decodeURIComponent(rxMatch[1])
    const all = [...state.delivered, ...state.sent]
    const target = all.find(m => m.id === id)
    if (!target) return json(404, { detail: 'not found' })
    const emoji = String(body?.emoji || '')
    const op = String(body?.op || 'add')
    const cur = target.reactions || []
    if (op === 'remove') {
      target.reactions = cur.filter(r => !(r.actor_kind === 'user' && r.actor_id === '@user' && r.emoji === emoji))
    } else if (!cur.some(r => r.actor_kind === 'user' && r.actor_id === '@user' && r.emoji === emoji)) {
      target.reactions = [...cur, rx(emoji, 'user', 'user', '@user', '2026-12-06T14:03:00Z')]
    }
    return json(200, {
      ok: true, message_id: id, emoji, active: op === 'add', changed: true,
      reactions: target.reactions, hub_delivery: 'local', woke_author: false,
    })
  }

  if (pathname === '/api/orgs/acme/settings' && req.method === 'POST') {
    if (body?.reaction_wake) state.reaction_wake = body.reaction_wake
    return json(200, { ok: true, reaction_wake: state.reaction_wake })
  }

  return json(200, {})
})

await new Promise(resolve => server.listen(0, '127.0.0.1', resolve))
const port = server.address().port
let result
try {
  result = await runDesktop(
    { dir: evidence, url: `http://127.0.0.1:${port}`, token: '', org: '', run: { ui: 'reactions-probe' } },
    path.join(here, 'reactions-visual.cjs'),
    {
      out: path.join(evidence, 'desktop'),
      timeout: 240000,
      electron: path.join(dependencies, 'electron/dist/electron.exe'),
    },
  )
} finally {
  server.close()
}

result.engineCalls = calls
writeFileSync(path.join(evidence, 'result.json'), JSON.stringify(result, null, 2))
if (!result.ok) {
  console.log(JSON.stringify({ ok: false, error: result.error, out: evidence }))
  process.exit(1)
}

const errors = (result.consoleErrors || []).filter(e => !/Electron Security Warning/.test(e))
const checked = []
if (flag === '--expect') {
  const v = result.value
  assert.equal(result.session.electron, 0, 'Session 0 required')
  assert.equal(result.guards.muted, true, 'audio muted')
  assert.equal(result.guards.clipboardStub, true, 'clipboard stubbed')
  assert.equal(result.guards.clipboardPermissions, 'denied', 'clipboard denied')
  assert.deepEqual(errors, [], `no console errors: ${JSON.stringify(errors)}`)

  assert.equal(v.dm.firstActionLabel, 'React', '[React] is first in .dm-actions')
  assert.equal(v.dm.inAlignedEnd, false, 'incoming pills left-aligned')
  assert.equal(v.dm.outAlignedEnd, true, 'outgoing pills right-aligned')
  assert.ok(v.dm.pickerRect && v.dm.pickerRect.top >= 36 && v.dm.pickerRect.left >= 8, `picker clamped below 32px titlebar: ${JSON.stringify(v.dm.pickerRect)}`)
  assert.equal(v.dm.pickerStaysOnMouseLeave, true, 'picker stays open on mouseLeave')
  assert.equal(v.dm.ctxStripCount, 7, 'context menu quick-emoji strip has 7 emoji buttons')
  assert.equal(v.dm.ctxMoreCount, 1, 'context menu quick-emoji strip has "+" button')
  assert.ok(v.dm.fullPickerDark?.rect && v.dm.fullPickerDark.rect.top >= 36 && v.dm.fullPickerDark.rect.left >= 8, `full emoji picker clamped below 32px titlebar: ${JSON.stringify(v.dm.fullPickerDark)}`)
  assert.equal(v.dm.fullPickerDark.focused, true, 'full emoji picker focuses search on open')
  assert.equal(v.dm.fullPickerDark.hasRecentHeart, true, 'Recently used row shows prior quick-7 ❤️ reaction')
  assert.equal(v.dm.fullPickerDark.tabs, 10, 'Recent + 9 Unicode category tabs')
  assert.equal(v.dm.fullPickerDark.tones, 6, '6 Fitzpatrick skin-tone swatches')
  assert.equal(v.dm.fullPickerSearch.hasTonedThumbs, true, 'skin tone + search displays 👍🏽')
  assert.equal(v.dm.afterAddHasHeart, true, 'picking ❤️ adds pill via POST /reactions')
  assert.equal(v.dm.passiveUpdateAddedEyes, true, 'passive reaction update adds 👀 pill')
  assert.equal(v.dm.toastCount, 0, 'zero toasts on normal reaction & passive update')
  checked.push('dm-actions', 'picker-geometry', 'ctxmenu-strip', 'full-emoji-picker', 'toggle-post', 'passive-update')

  // Windows flag emoji font + real rendered-glyph pixel checks (picker grid, footer preview, reaction pill, message bubble, pirate flag control)
  const fl = v.flags
  assert.ok(fl, 'flags probe results recorded')
  assert.equal(fl.lazyBeforeFlags?.declared, true, `Twemoji Country Flags @font-face declared: ${JSON.stringify(fl.lazyBeforeFlags)}`)
  assert.equal(fl.lazyBeforeFlags?.status, 'unloaded', `flag font stays lazily unloaded before any flag renders: ${JSON.stringify(fl.lazyBeforeFlags)}`)
  assert.equal(fl.lazyBeforeFlags?.fontRequestsCount, 0, `zero flag WOFF2 requests before any flag renders: ${JSON.stringify(fl.lazyBeforeFlags)}`)
  assert.equal(fl.afterFlags?.status, 'loaded', `Twemoji Country Flags loaded once flags render: ${JSON.stringify(fl.afterFlags)}`)
  assert.ok(fl.afterFlags?.fontRequestsCount >= 1, `local flag WOFF2 served from same origin: ${JSON.stringify(fl.afterFlags)}`)
  assert.ok(fl.bsCell && fl.bsCell.aqua2x2 >= 5 && fl.bsCell.yellow2x2 >= 3, `Bahamas flag cell renders color flag (not monochrome BS letters): ${JSON.stringify(fl.bsCell)}`)
  assert.ok(fl.cqCell && fl.cqCell.red2x2 >= 5, `Sark (CQ, Unicode 16.0) flag cell renders color flag: ${JSON.stringify(fl.cqCell)}`)
  assert.ok(fl.gbEngCell && fl.gbEngCell.red2x2 >= 5, `England subdivision flag cell renders red cross (not plain black flag): ${JSON.stringify(fl.gbEngCell)}`)
  assert.ok(fl.footerPreview && fl.footerPreview.aqua2x2 >= 4 && fl.footerPreview.yellow2x2 >= 2, `picker footer preview renders Bahamas flag in color: ${JSON.stringify(fl.footerPreview)}`)
  assert.ok(fl.reactionPill && fl.reactionPill.aqua2x2 >= 3, `reaction pill renders Bahamas flag in color: ${JSON.stringify(fl.reactionPill)}`)
  assert.ok(fl.messageBubble && fl.messageBubble.aqua2x2 >= 4 && fl.messageBubble.red2x2 >= 5, `message bubble renders flags in color: ${JSON.stringify(fl.messageBubble)}`)
  assert.ok(fl.pirateControl && fl.pirateControl.ratio <= 1.45, `pirate flag 🏴‍☠️ stays a single glyph (not split into black flag + skull): ${JSON.stringify(fl.pirateControl)}`)
  checked.push('flag-emoji-rendering')

  assert.equal(v.classic.rowHasCompactPills, true, 'MailRowView renders compact pill summary')
  assert.equal(v.classic.readPaneHasAdd, true, 'MailReadPane renders interactive [+] button')
  checked.push('classic-mailbox')

  assert.equal(v.orginbox.readOnlyPillCount >= 2, true, 'OrgInboxModal shows local + external reactions')
  assert.equal(v.orginbox.buttonCount, 0, 'OrgInboxModal is strictly read-only (Q5-A)')
  assert.match(v.orginbox.tooltips, /planner/)
  assert.match(v.orginbox.tooltips, /@net:alice\.3f9c2a/)
  checked.push('orginbox-readonly')

  assert.deepEqual(v.policies.options, [
    ['never', 'Never wake'],
    ['first', 'Only first wakes'],
    ['always', 'Always wake'],
  ], 'exact reaction_wake labels')
  assert.equal(v.policies.initialValue, 'first')
  const settingsSave = calls.find(c => c.method === 'POST' && c.path === '/api/orgs/acme/settings')
  assert.ok(settingsSave && settingsSave.body?.reaction_wake === 'always', `Policies autosaved reaction_wake=always: ${JSON.stringify(settingsSave)}`)
  assert.equal(settingsSave.body?.expect?.reaction_wake, 'first', 'Policies save included expect.reaction_wake')
  assert.equal(v.lightCaptured, true, 'light theme captured')
  checked.push('policies-setting', 'dark-and-light')
}

console.log(JSON.stringify({ ok: true, out: evidence, checked, shots: result.shots?.map(s => s.name) }))
