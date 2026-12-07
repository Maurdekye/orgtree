// Session 0 muted offscreen Electron visual capture for transcript reaction cards:
//   - Ordinary Message card beside first-reaction, change, and removed-all cards (dark + light)
//   - Pending/delivering reaction card dedup vs genuinely queued reaction card (dark + light)
// Usage:
//   node apps/desktop/renderer/tests/reactions-transcript-visual.mjs <build-output> <evidence> <node_modules> [--expect] [--before] [--src-root <path>]

delete process.env.ELECTRON_RUN_AS_NODE
import { createRequire } from 'node:module'
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { createServer } from 'node:http'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import assert from 'node:assert/strict'
import { runDesktop } from '../../../../tools/rig/desktop.mjs'

const here = path.dirname(fileURLToPath(import.meta.url))
const args = process.argv.slice(2)
const positional = []
let expectFlag = false
let beforeFlag = false
let srcRootArg = null
for (let i = 0; i < args.length; i++) {
  const a = args[i]
  if (a === '--expect') expectFlag = true
  else if (a === '--before') beforeFlag = true
  else if (a === '--src-root' && i + 1 < args.length) srcRootArg = args[++i]
  else positional.push(a)
}
const [outputArg, evidenceArg, dependenciesArg] = positional
if (!outputArg || !evidenceArg || !dependenciesArg) {
  throw new Error('Supply build-output, evidence and the real dependency root (a node_modules folder)')
}
const output = path.resolve(outputArg)
const evidence = path.resolve(evidenceArg)
const dependencies = path.resolve(dependenciesArg)
const srcRoot = srcRootArg ? path.resolve(srcRootArg) : path.resolve(here, '../src')
const require = createRequire(path.join(dependencies, '../package.json'))
const esbuild = require('esbuild')

mkdirSync(output, { recursive: true })
mkdirSync(evidence, { recursive: true })

const plugins = srcRootArg ? [{
  name: 'src-root-redirect',
  setup(build) {
    build.onResolve({ filter: /^\.\.\/src\// }, (a) => {
      const rel = a.path.slice('../src/'.length)
      return build.resolve('./' + rel, { resolveDir: srcRoot, kind: a.kind })
    })
  },
}] : []

const built = await esbuild.build({
  entryPoints: [path.join(here, 'reactions-transcript-visual.tsx')],
  outfile: path.join(output, 'probe.js'),
  nodePaths: [dependencies],
  bundle: true,
  platform: 'browser',
  format: 'iife',
  jsx: 'automatic',
  logLevel: 'warning',
  metafile: true,
  plugins,
  loader: { '.woff2': 'dataurl', '.woff': 'dataurl', '.ttf': 'dataurl', '.png': 'dataurl', '.svg': 'dataurl' },
  define: { 'process.env.NODE_ENV': '"production"' },
})
esbuild.stop()

const reacts = Object.keys(built.metafile.inputs)
  .map(f => f.split(String.fromCharCode(92)).join('/'))
  .filter(f => f.endsWith('node_modules/react/index.js'))
assert.equal(reacts.length, 1, `one React root in the bundle: ${JSON.stringify(reacts)}`)

let componentCss = ''
try { componentCss = readFileSync(path.join(output, 'probe.css'), 'utf8') } catch {}
const css = readFileSync(path.join(srcRoot, 'styles.css'), 'utf8') + '\n' + componentCss

const targetQuote = {
  kind: 'mail',
  box: 'user',
  id: 'mb75b2b4f6ee0',
  from: 'coordinator-opus',
  at: '2026-12-07T11:25:00.000Z',
  gist: 'Orgtree 4.10.0-alpha.1 built and ready for live testing.',
}

const comparisonChat = {
  busy: false,
  queued: 0,
  responding: false,
  last_error: null,
  occupancy: 18400,
  live: [],
  mail_pending: 0,
  pending_mail: [],
  has_older: false,
  before: null,
  after: '1:4',
  conversation_id: 'a-coord',
  messages: [
    {
      role: 'user',
      row_id: 'r-msg-1',
      event_id: 'r-msg-1',
      seq: 1,
      ts: '2026-12-07T11:27:00.000Z',
      text: 'Looks solid — running through the alpha.1 checks now.',
      segments: [{
        kind: 'mail',
        rows: [{
          id: 'm-user-reply-1',
          from: '@user',
          kind: 'message',
          body: 'Looks solid — running through the alpha.1 checks now.',
          at: '2026-12-07T11:27:00.000Z',
          notice: false,
          reply_to: targetQuote,
          replies: [targetQuote],
        }],
      }],
      tokens: {
        count: 340,
        estimated: true,
        own: [{ id: 'm-user-reply-1', count: 140, estimated: true }],
        extra: 200,
        extras: [{ label: 'Org state', count: 200 }],
      },
    },
    {
      role: 'user',
      row_id: 'r-rx-1',
      event_id: 'r-rx-1',
      seq: 2,
      ts: '2026-12-07T11:27:22.000Z',
      text: 'Reacted 👍',
      segments: [{
        kind: 'mail',
        rows: [{
          id: 'm3b36359e9c51',
          from: '@user',
          kind: 'reaction',
          body: 'Reacted 👍',
          at: '2026-12-07T11:27:22.000Z',
          notice: false,
          reply_to: targetQuote,
          replies: [targetQuote],
        }],
      }],
      tokens: {
        count: 320,
        estimated: true,
        own: [{ id: 'm3b36359e9c51', count: 120, estimated: true }],
        extra: 200,
        extras: [{ label: 'Org state', count: 200 }],
      },
    },
    ...(beforeFlag ? [] : [{
      role: 'user',
      row_id: 'r-rx-2',
      event_id: 'r-rx-2',
      seq: 3,
      ts: '2026-12-07T11:27:52.000Z',
      text: 'Changed reaction: 😂 😮, removed 👍\n\nRemoved reaction 👍',
      segments: [{
        kind: 'mail',
        rows: [
          {
            from: '@user',
            kind: 'reaction',
            body: 'Changed reaction: 😂 😮, removed 👍',
            at: '2026-12-07T11:27:52.000Z',
            notice: false,
            reply_to: targetQuote,
            replies: [targetQuote],
          },
          {
            from: 'agy-stall-neon',
            kind: 'reaction',
            body: 'Removed reaction 👍',
            at: '2026-12-07T11:29:35.000Z',
            notice: false,
            reply_to: targetQuote,
            replies: [targetQuote],
          },
        ],
      }],
    }]),
  ],
}

const dedupChat = {
  busy: true,
  queued: 0,
  responding: true,
  last_error: null,
  occupancy: 19200,
  live: [],
  mail_pending: 2,
  has_older: false,
  before: null,
  after: '1:2',
  conversation_id: 'a-dedup',
  messages: [
    {
      role: 'user',
      row_id: 'r-dedup-1',
      event_id: 'r-dedup-1',
      seq: 1,
      ts: '2026-12-07T11:32:00.000Z',
      text: 'Reacted 👀',
      segments: [{
        kind: 'mail',
        rows: [{
          id: 'm8a9c4a6d10ec',
          from: '@net:alice.3f9c2a',
          kind: 'reaction',
          body: 'Reacted 👀',
          at: '2026-12-07T11:32:00.000Z',
          notice: false,
          reply_to: targetQuote,
          replies: [targetQuote],
        }],
      }],
      tokens: {
        count: 315,
        estimated: true,
        own: [{ id: 'm8a9c4a6d10ec', count: 115, estimated: true }],
        extra: 200,
        extras: [{ label: 'Org state', count: 200 }],
      },
    },
  ],
  pending_mail: [
    {
      id: 'm8a9c4a6d10ec',
      from: '@net:alice.3f9c2a',
      kind: 'reaction',
      body: 'Reacted 👀',
      at: '2026-12-07T11:32:00.000Z',
      delivering: true,
      stage: 'turn',
      reply_to: targetQuote,
      replies: [targetQuote],
    },
    {
      id: 'm-rx-queued',
      from: '@user',
      kind: 'reaction',
      body: 'Reacted ✅',
      at: '2026-12-07T11:32:08.000Z',
      delivering: true,
      stage: 'turn',
      reply_to: targetQuote,
      replies: [targetQuote],
    },
  ],
}

const html = '<!doctype html><html lang="en"><meta charset="utf-8"><link rel="stylesheet" href="/probe.css"><div id="root"></div><script src="/probe.js"></script></html>'

const server = createServer((req, res) => {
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
  const json = (obj) => {
    res.writeHead(200, { 'Content-Type': 'application/json; charset=utf-8' })
    res.end(JSON.stringify(obj))
  }
  if (pathname === '/api/orgs/orgtree/nodes/coordinator-opus/chat') return json(comparisonChat)
  if (pathname === '/api/orgs/orgtree/nodes/dedup-check/chat') return json(dedupChat)
  return json({})
})

await new Promise(resolve => server.listen(0, '127.0.0.1', resolve))
const port = server.address().port
let result
try {
  result = await runDesktop(
    { dir: evidence, url: `http://127.0.0.1:${port}`, token: '', org: '', run: { ui: 'reactions-transcript-probe' } },
    path.join(here, 'reactions-transcript-visual.cjs'),
    {
      out: path.join(evidence, 'desktop'),
      timeout: 240000,
      electron: path.join(dependencies, 'electron/dist/electron.exe'),
    },
  )
} finally {
  server.close()
}

writeFileSync(path.join(evidence, 'result.json'), JSON.stringify(result, null, 2))
if (!result.ok) {
  console.log(JSON.stringify({ ok: false, error: result.error, out: evidence }))
  process.exit(1)
}

const errors = (result.consoleErrors || []).filter(e => !/Electron Security Warning/.test(e))
const checked = []
if (expectFlag) {
  const v = result.value
  assert.equal(result.session.electron, 0, 'Session 0 required')
  assert.equal(result.guards.muted, true, 'audio muted')
  assert.equal(result.guards.clipboardStub, true, 'clipboard stubbed')
  assert.equal(result.guards.clipboardPermissions, 'denied', 'clipboard denied')
  assert.deepEqual(errors, [], `no console errors: ${JSON.stringify(errors)}`)

  if (beforeFlag) {
    // BEFORE (0087db4): proves both bugs visibly on base in dark + light themes
    for (const [label, snap] of [['dark', v.comparisonDark], ['light', v.comparisonLight]]) {
      assert.equal(snap.totalCards, 2, `${label} BEFORE: ordinary + first reaction (no change cards yet)`)
      assert.equal(snap.reactions[0].hasOrangePill, true, `${label} BEFORE has old orange pill`)
      assert.notEqual(snap.reactions[0].borderLeftColor, snap.ordinary.borderLeftColor, `${label} BEFORE has accent left bar`)
    }
    for (const [label, snap] of [['dark', v.dedupDark], ['light', v.dedupLight]]) {
      assert.equal(snap.deliveredForM8, 1, `${label} BEFORE: delivered reaction present`)
      assert.equal(snap.pendingForM8, 1, `${label} BEFORE reproduces duplicate pending reaction card`)
    }
    checked.push('before-styling-dark-light', 'before-duplicate-dark-light')
  } else {
    // AFTER: exact computed-style parity with ordinary Message card + zero duplicate in dark & light
    for (const [label, snap] of [['dark', v.comparisonDark], ['light', v.comparisonLight]]) {
      assert.equal(snap.totalCards, 4, `${label}: ordinary + first reaction + change + removed`)
      assert.equal(snap.reactionCount, 3, `${label}: 3 reaction cards`)
      assert.equal(snap.ordinary.headKindStrong, 'Message')
      for (const rxCard of snap.reactions) {
        assert.equal(rxCard.headKindStrong, 'Reaction', `${label}: bold Reaction label`)
        assert.equal(rxCard.headStrongWeight, snap.ordinary.headStrongWeight, `${label}: same bold header weight`)
        assert.equal(rxCard.hasOrangePill, false, `${label}: no orange pill`)
        assert.equal(rxCard.borderLeftColor, snap.ordinary.borderLeftColor, `${label}: neutral grey left bar matches Message`)
        assert.equal(rxCard.borderLeftWidth, snap.ordinary.borderLeftWidth, `${label}: same left bar width`)
        assert.equal(rxCard.borderTopColor, snap.ordinary.borderTopColor, `${label}: same neutral frame border`)
        assert.equal(rxCard.borderRadius, snap.ordinary.borderRadius, `${label}: same corner radius`)
        assert.equal(rxCard.bodyFontSize, snap.ordinary.bodyFontSize, `${label}: same message body text size`)
        assert.equal(rxCard.hasReplyPreview, true, `${label}: shared In reply to quote`)
      }
      assert.equal(snap.reactions[0].bodyText, 'Reacted 👍')
      assert.equal(snap.reactions[0].hasTokens, true, `${label}: token counts kept in header`)
      assert.equal(snap.reactions[1].bodyText, 'Changed reaction: 😂 😮, removed 👍')
      assert.equal(snap.reactions[2].bodyText, 'Removed reaction 👍')
    }
    for (const [label, snap, comp] of [['dark', v.dedupDark, v.comparisonDark], ['light', v.dedupLight, v.comparisonLight]]) {
      assert.equal(snap.deliveredForM8, 1, `${label}: m8a9c4a6d10ec renders once delivered`)
      assert.equal(snap.pendingForM8, 0, `${label}: m8a9c4a6d10ec stripped from pending_mail (no duplicate!)`)
      assert.equal(snap.pendingQueued, 1, `${label}: genuinely queued m-rx-queued stays pending`)
      assert.equal(snap.totalReactionCards, 2, `${label}: 1 delivered + 1 genuinely queued = 2`)
      assert.equal(snap.pendingHasOrangePill, false, `${label}: pending reaction card also drops orange pill`)
      assert.equal(snap.pendingHeadStrong, 'Reaction', `${label}: pending reaction card uses bold Reaction header`)
      assert.equal(snap.pendingBorderLeftColor, comp.ordinary.borderLeftColor, `${label}: pending reaction card uses neutral left bar`)
    }
    checked.push('after-styling-dark-light', 'after-change-cards', 'after-dedup-dark-light')
  }
}

console.log(JSON.stringify({ ok: true, mode: beforeFlag ? 'before' : 'after', out: evidence, checked, shots: result.shots?.map(s => s.name) }))
