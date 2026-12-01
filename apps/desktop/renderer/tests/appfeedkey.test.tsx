// appfeedkey.test.tsx — A VALUE'S READER RE-RENDERS FOR ITS VALUE, NOT FOR EVERY FEED FRAME.
//
// 4.8.1 perf fix 2 (ticket 4-8-1-canvas-performance-fixes-from-the-4-8-0-tw; perf check 4.8.0,
// 2026-12-01). `useAppRead`/`useAppValue` subscribed to the app feed's single revision, which moves
// on EVERY frame: any organization's notices, summary or working count, any other value. `App`
// reads the usage peeks and `OrgCanvas` the providers and accounts that way, so every feed frame
// re-rendered the whole canvas; in the user's stall log 97% of the blocked time was in a window
// doing exactly that. Staffing availability (`DeskModelButton`, Quick chat) also refetched over HTTP
// on every frame through the same revision.
//
// ANTI-VACUITY: each reader is also shown to update when ITS key (or any value, for the values
// version) changes, so "never re-renders" cannot pass.
//
// Run:  node apps/desktop/renderer/tests/run.mjs appfeedkey

import { flush, inAct, mountView } from './harness'
import test from 'node:test'
import assert from 'node:assert/strict'
import * as feed from '../src/appfeed'

// at b76236f there is no values-only version: fall back to the feed revision those readers used
const useValuesVersion: () => unknown = (feed as unknown as { useAppValuesVersion?: () => unknown }).useAppValuesVersion
  ?? (() => feed.useAppFeed().version)

test('AK1 a value reader ignores other frames; the values version ignores organization frames', async () => {
  const globals = globalThis as unknown as Record<string, unknown>
  const saved = { fetch: globals.fetch, WebSocket: globals.WebSocket }
  const sockets: Socket[] = []
  class Socket {
    onmessage: ((event: { data: string }) => void) | null = null
    onclose: (() => void) | null = null
    onerror: (() => void) | null = null
    constructor(readonly url: string) { sockets.push(this) }
    close() { this.onclose?.() }
    frame(value: unknown) { this.onmessage?.({ data: JSON.stringify(value) }) }
  }
  const epoch = 'app-key-test'
  const registry = { type: 'registry_snapshot', epoch, cursor: { app_uuid: 'app', incarnation: 'i', rev: 1 },
    records: [{ entity: 'registry_org', id: '1', body: { org_id: 1, slug: 'one', org_uuid: 'u1', state: 'active',
      state_reason: null, unavailable_step: null, attempts: 0, report_path: null } }] }
  const copy = { type: 'app_snapshot', epoch, seq: 1, registry, summaries: {}, notices: {},
    runtime: { values: { providers: { epoch, seq: 1, value: 'p1' }, accounts: { epoch, seq: 1, value: 'a1' } }, orgs: {} } }
  globals.WebSocket = Socket
  globals.fetch = async () => ({ ok: true, headers: new Headers(), json: async () => copy })
  let readerRenders = 0, valuesRenders = 0
  function Reader() {
    readerRenders++
    return <i className="reader">{String(feed.useAppRead<string>('providers', async () => 'legacy'))}</i>
  }
  function Values() { valuesRenders++; useValuesVersion(); return <b /> }
  let mounted: Awaited<ReturnType<typeof mountView>> | undefined
  try {
    mounted = await mountView(<><Reader /><Values /></>, el => el)
    await flush()
    const socket = sockets[0]!
    await inAct(() => socket.frame(copy))
    await flush()
    assert.equal(mounted.el.querySelector('.reader')?.textContent, 'p1', 'positive control: the reader shows its value')
    const r0 = readerRenders, v0 = valuesRenders
    let seq = 1
    for (let i = 0; i < 5; i++) {
      await inAct(() => socket.frame({ type: 'org_notices', epoch, seq: ++seq, org_id: 1, org_uuid: 'u1', incarnation: 'i', rev: seq, notices: [{ id: `n${i}` }] }))
      await inAct(() => socket.frame({ type: 'org_summary', epoch, seq: ++seq, org_id: 1, org_uuid: 'u1', incarnation: 'i', rev: seq,
        body: { name: 'one', nodes: 3 + i, live: 2, created: null, net_slug: null, cost_usd_total: i } }))
      await inAct(() => socket.frame({ type: 'app_runtime', epoch, seq: ++seq, orgs: { '1': { epoch, seq, working: i } } }))
    }
    await flush()
    assert.equal(readerRenders - r0, 0, `15 organization frames re-rendered a providers reader ${readerRenders - r0} times`)
    assert.equal(valuesRenders - v0, 0, `15 organization frames moved the values version ${valuesRenders - v0} times (each one refetched staffing availability)`)
    await inAct(() => socket.frame({ type: 'app_runtime', epoch, seq: ++seq, values: { accounts: { epoch, seq, value: 'a2' } } }))
    await flush()
    assert.equal(readerRenders - r0, 0, 'another key\'s value must not re-render the providers reader')
    assert.ok(valuesRenders - v0 >= 1, 'a value change still moves the values version')
    await inAct(() => socket.frame({ type: 'app_runtime', epoch, seq: ++seq, values: { providers: { epoch, seq, value: 'p2' } } }))
    await flush()
    assert.ok(readerRenders - r0 >= 1, 'its own key still re-renders the reader')
    assert.equal(mounted.el.querySelector('.reader')?.textContent, 'p2')
  } finally {
    await mounted?.unmount()
    globals.fetch = saved.fetch; globals.WebSocket = saved.WebSocket
  }
})
