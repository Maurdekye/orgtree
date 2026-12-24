// localmcp.test.tsx — App settings > Other programs: the switch, the key that
// is shown once, and the port (docs/rust-engine/local-mcp.md).
//
// Run:  node tests/run.mjs localmcp
import { flush, inAct, mountView } from './harness'
import test from 'node:test'
import type { TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { LocalMcpSettings } from '../src/canvas/localmcp'
import type { LocalMcpView } from '../src/localmcp'

const KEY = 'ab'.repeat(32)
const at = (port: number) => `http://127.0.0.1:${port}/orgtree/mcp`
const line = (key: string, port = 7432) => `claude mcp add --transport http --scope user orgtree ${at(port)} --header "Authorization: Bearer ${key}"`
const view = (patch: Partial<LocalMcpView> = {}): LocalMcpView => ({
  on: false, port: 7432, default_port: 7432, url: at(7432), state: 'off', reason: null, key: null, ...patch,
})

type Call = { url: string; method: string; body: unknown }
let feeds = 0

/** The app feed as in remoteaccess.test.tsx: pushed values, and every HTTP call recorded and answered. */
function world(t: TestContext, answer: (call: Call) => unknown) {
  const globals = globalThis as unknown as Record<string, unknown>
  const saved = { fetch: globals.fetch, WebSocket: globals.WebSocket }
  const log: string[] = []
  const calls: Call[] = []
  const sockets: Socket[] = []
  class Socket {
    onmessage: ((event: { data: string }) => void) | null = null
    onclose: (() => void) | null = null
    onerror: (() => void) | null = null
    constructor(readonly url: string) { sockets.push(this) }
    close() { this.onclose?.() }
    frame(value: unknown) { this.onmessage?.({ data: JSON.stringify(value) }) }
  }
  const epoch = 'lm' + (++feeds)
  const copy = { type: 'app_snapshot', epoch, seq: 1,
    registry: { type: 'registry_snapshot', epoch, cursor: { app_uuid: 'app', incarnation: epoch, rev: 1 }, records: [] },
    summaries: {}, notices: {}, runtime: { values: {}, orgs: {} } }
  globals.WebSocket = Socket
  globals.fetch = async (input: unknown, init?: RequestInit) => {
    const url = String(input)
    if (url === '/api/app/records') return new Response(JSON.stringify(copy))
    const call = { url, method: init?.method ?? 'GET', body: typeof init?.body === 'string' ? JSON.parse(init.body) : undefined }
    calls.push(call)
    log.push(`${call.method} ${url}`)
    const said = answer(call)
    if (said instanceof Response) return said
    return new Response(JSON.stringify(said ?? {}))
  }
  t.after(() => { Object.assign(globals, saved) })
  let seq = 1
  return {
    log, calls,
    /** open the feed (once) and push app values */
    async push(values: Record<string, unknown>) {
      await inAct(() => flush(8))
      assert.ok(sockets.length >= 1, 'the app feed opened its socket')
      const socket = sockets[sockets.length - 1]!
      if (seq === 1) await inAct(() => socket.frame(copy))
      seq += 1
      const at = seq
      await inAct(() => socket.frame({ type: 'app_runtime', epoch, seq: at,
        values: Object.fromEntries(Object.entries(values).map(([key, value]) => [key, { epoch, seq: at, value }])) }))
      await inAct(() => flush(6))
    },
  }
}

test('Other programs: off at first, the key once, a new key only after a warning, the port, a port that is taken', async (t) => {
  const made = { created_at: '2026-12-24T10:00:00Z', last_used_at: null }
  let now = view()
  let fail: string | null = null
  const w = world(t, (call) => {
    if (call.url === '/api/local-mcp' && call.method === 'GET') return now
    if (fail) return new Response(JSON.stringify({ detail: fail }), { status: 500 })
    if (call.url === '/api/local-mcp/key') { now = { ...now, key: { ...made, created_at: '2026-12-24T11:00:00Z' } }; return { ...now, made: { key: 'cd'.repeat(32), command: line('cd'.repeat(32)) } } }
    const body = call.body as { on?: boolean; port?: number }
    if (body.port) { now = { ...now, port: body.port, url: at(body.port) }; return now }
    const first = body.on && !now.key
    now = { ...now, on: !!body.on, state: body.on ? 'on' : 'off', key: now.key ?? made }
    return first ? { ...now, made: { key: KEY, command: line(KEY) } } : now
  })
  const copied: string[] = [], toasts: string[] = []
  Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText: async (text: string) => { copied.push(text) } } })
  const page = await mountView(<div id="page"><LocalMcpSettings toast={(lines) => { toasts.push(...lines) }} /></div>, (el) => el)
  t.after(() => page.unmount())
  const doc = page.el.ownerDocument
  const text = () => page.el.querySelector('#page')!.textContent!
  await w.push({})
  assert.equal(text(), '', 'an engine that offers nothing has no page')

  await w.push({ local_mcp: now })
  const toggle = () => page.el.querySelector('input[role="switch"]') as HTMLInputElement
  const button = (label: string, within: ParentNode = doc.body) => [...within.querySelectorAll('button')].find((b) => b.textContent === label) as HTMLButtonElement
  const press = async (b: HTMLElement) => { await inAct(() => { b.click() }); await inAct(() => flush(10)) }
  const dialog = () => doc.querySelector('[aria-label="Connect a program"]') as HTMLElement | null
  assert.equal(toggle().checked, false)
  assert.match(text(), /including hiring agents that run commands on this computer/)
  assert.ok(!text().includes(at(7432)), 'no address while nothing listens')
  assert.equal(button('New key...'), undefined)

  // on: the first key, shown once
  await press(toggle())
  assert.deepEqual(w.calls.filter((c) => c.method !== 'GET').map((c) => [c.method, c.url, c.body]), [['PUT', '/api/local-mcp', { on: true }]])
  assert.ok(dialog()!.textContent!.includes(line(KEY)))
  assert.match(dialog()!.textContent!, /shown only now/)
  assert.equal(dialog()!.querySelectorAll('code').length, 4)
  for (const secret of dialog()!.querySelectorAll('code')) {
    if (secret.textContent!.includes(KEY)) assert.equal(secret.getAttribute('data-streamer-field'), 'secret')
  }
  await press(button('Copy', dialog()!))
  assert.deepEqual(copied, [line(KEY)])
  await press(button('Done', dialog()!))
  assert.equal(dialog(), null)
  await w.push({ local_mcp: now })
  assert.ok(!doc.body.textContent!.includes(KEY), 'the key is gone with the dialog')
  assert.equal(toggle().checked, true)
  assert.ok(text().includes(at(7432)))
  assert.match(text(), /Not used since Orgtree started/)

  // a new key says what it breaks before it is made
  await press(button('New key...'))
  assert.equal(w.calls.some((c) => c.url === '/api/local-mcp/key'), false)
  assert.match(doc.body.textContent!, /The old key stops working at once/)
  await press(button('Make a new key'))
  assert.ok(dialog()!.textContent!.includes('cd'.repeat(32)))
  await press(button('Done', dialog()!))

  // the port another program has
  now = { ...now, state: 'blocked', reason: 'Port 7432 is in use on this computer. Choose another port, or close the program that has it.' }
  await w.push({ local_mcp: now })
  assert.match(text(), /Port in use/)
  assert.match(text(), /Port 7432 is in use on this computer/)

  // a change that failed is said, and nothing pretends it happened
  fail = 'could not save the setting for other programs'
  await press(toggle())
  assert.match(page.el.querySelector('[role="alert"]')!.textContent!, /could not save/)
  assert.equal(toggle().checked, true)
  fail = null
  await press(toggle())
  assert.equal(toasts.at(-1), 'Other programs can no longer control Orgtree')
})
