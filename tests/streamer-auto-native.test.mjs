import test from 'node:test'
import assert from 'node:assert/strict'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { createRequire } from 'node:module'
import { buildSync } from 'esbuild'

const temp = fs.mkdtempSync(path.join(os.tmpdir(), 'orgtree-streamer-native-'))
test.after(() => fs.rmSync(temp, { recursive: true, force: true }))

const out = path.join(temp, 'streamer-auto.cjs')
buildSync({
  entryPoints: ['apps/desktop/main/streamer-auto.ts'],
  outfile: out,
  bundle: true,
  platform: 'node',
  format: 'cjs',
  write: true,
})
const mod = createRequire(import.meta.url)(out)

test('createProcessLister queries POST /api/desktop/processes with zero fallback spawns when engine is attached', async () => {
  assert.equal(typeof mod.createProcessLister, 'function', 'streamer-auto exports createProcessLister')
  let fallbackCalls = 0
  const calls = []
  const lister = mod.createProcessLister(
    () => ({ origin: 'http://127.0.0.1:41234', token: 'secret-tok' }),
    {
      fallback: async () => { fallbackCalls++; return new Set(['explorer.exe']) },
      fetchImpl: async (url, init) => {
        calls.push({ url, method: init.method, headers: init.headers, body: JSON.parse(init.body), redirect: init.redirect })
        const matched = calls.length === 1 ? ['OBS64.exe'] : []
        return { ok: true, status: 200, json: async () => ({ matched }) }
      },
    },
  )

  const hit = await lister()
  assert.equal(fallbackCalls, 0, 'tasklist/ps fallback must not run while engine answers')
  assert.equal(calls.length, 1)
  assert.equal(calls[0].url, 'http://127.0.0.1:41234/api/desktop/processes')
  assert.equal(calls[0].method, 'POST')
  assert.equal(calls[0].redirect, 'error')
  assert.equal(calls[0].headers['X-Orgtree-Desktop-Token'], 'secret-tok')
  assert.deepEqual(calls[0].body.names, [...mod.STREAMING_APPS])
  assert.equal(mod.detectStreamingApp(hit), 'OBS')

  const clear = await lister()
  assert.equal(fallbackCalls, 0)
  assert.ok(clear instanceof Set && clear.size === 0, 'empty matched array is a readable negative verdict, not null')
  assert.equal(mod.detectStreamingApp(clear), null)
})

test('createProcessLister falls back before attach, on non-loopback origin, on 404/501, and on network error', async () => {
  assert.equal(typeof mod.createProcessLister, 'function')
  let fallbackCalls = 0
  let fetchCalls = 0
  let ep = { origin: '', token: '' }
  let nextResp = () => { throw new Error('ECONNREFUSED') }

  const lister = mod.createProcessLister(() => ep, {
    fallback: async () => { fallbackCalls++; return new Set(['explorer.exe']) },
    fetchImpl: async () => { fetchCalls++; return nextResp() },
  })

  // Before engine attaches (startup verdict): uses fallback without hitting fetch
  assert.ok((await lister()) instanceof Set)
  assert.equal(fallbackCalls, 1)
  assert.equal(fetchCalls, 0)

  // Non-loopback origin must never receive desktop token
  ep = { origin: 'http://192.168.1.50:41234', token: 'secret-tok' }
  assert.ok((await lister()) instanceof Set)
  assert.equal(fallbackCalls, 2)
  assert.equal(fetchCalls, 0)

  // Network error falls back
  ep = { origin: 'http://127.0.0.1:41234', token: 'secret-tok' }
  assert.ok((await lister()) instanceof Set)
  assert.equal(fallbackCalls, 3)
  assert.equal(fetchCalls, 1)

  // Older engine (404) and unsupported OS (501) fall back
  for (const status of [404, 501]) {
    nextResp = () => ({ ok: false, status, json: async () => ({}) })
    assert.ok((await lister()) instanceof Set)
  }
  assert.equal(fallbackCalls, 5)
  assert.equal(fetchCalls, 3)

  // Engine OS enumeration failure (503) or malformed body returns null (unreadable verdict, no false clear)
  nextResp = () => ({ ok: false, status: 503, json: async () => ({ error: 'snapshot failed' }) })
  assert.equal(await lister(), null)
  assert.equal(fallbackCalls, 5, '503 is an unreadable listing, not a fallback spawn storm')

  nextResp = () => ({ ok: true, status: 200, json: async () => ({ matched: 'bad' }) })
  assert.equal(await lister(), null)
})

test('listProcProcessNames enumerates synthetic /proc entries asynchronously without subprocesses', async () => {
  assert.equal(typeof mod.listProcProcessNames, 'function', 'streamer-auto exports listProcProcessNames')
  const fakeProc = path.join(temp, 'proc')
  fs.mkdirSync(path.join(fakeProc, '1'), { recursive: true })
  fs.writeFileSync(path.join(fakeProc, '1', 'comm'), 'systemd\n')
  fs.mkdirSync(path.join(fakeProc, '4242'), { recursive: true })
  fs.writeFileSync(path.join(fakeProc, '4242', 'comm'), 'OBS\n')
  fs.mkdirSync(path.join(fakeProc, 'self'), { recursive: true }) // non-numeric ignored

  const names = await mod.listProcProcessNames(fakeProc)
  assert.ok(names instanceof Set)
  assert.equal(names.has('systemd'), true)
  assert.equal(names.has('obs'), true)
  assert.equal(mod.detectStreamingApp(names), 'OBS')

  const emptyProc = path.join(temp, 'empty-proc')
  fs.mkdirSync(emptyProc, { recursive: true })
  assert.equal(await mod.listProcProcessNames(emptyProc), null, 'empty /proc is unreadable')
  assert.equal(await mod.listProcProcessNames(path.join(temp, 'missing-proc')), null)
})

test('main/index.ts wires StreamerAuto through createProcessLister against the engine endpoint', () => {
  const indexSrc = fs.readFileSync('apps/desktop/main/index.ts', 'utf8')
  assert.match(indexSrc, /createProcessLister\s*\(/, 'index.ts wires StreamerAuto through createProcessLister')
})
