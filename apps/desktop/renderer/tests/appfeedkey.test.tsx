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
import fs from 'node:fs'
import path from 'node:path'
import * as feed from '../src/appfeed'
import { useNativeNotifications } from '../src/notifications'
import { useOrgStatus } from '../src/orgstatus'
import { ActiveAgentSummary } from '../src/shell/treeinfo'
import { eventFanout } from './heldevents'
import type { TreeNode, TreePayload } from '../src/types'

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

test('AK2 notifications, closed org status, and ActiveAgentSummary ignore unrelated app-feed frames', async () => {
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
  const fan = eventFanout()
  const shown: unknown[] = []
  Object.defineProperty(window, 'orgtreeDesktop', {
    configurable: true,
    value: {
      getPreferences: async () => ({
        notificationsEnabled: true, notifyQuestions: true, notifyUrgentMail: true,
        notifyTerminalFailures: true, notifyDocketAttention: true, notifyMentions: true,
        notifyAllMail: true, notifyDocuments: true, notifyFrozen: true, notifyWhileFocused: true,
      }),
      onEvent: fan.onEvent,
      notify: async (n: unknown) => { shown.push(n); return true },
      syncNotifications: async () => {},
      setPendingAttention: async () => {},
    },
  })
  const epoch = 'app-narrow-test'
  const mkReg = (rev: number, extra: unknown[] = []) => ({
    type: 'registry_snapshot', epoch, cursor: { app_uuid: 'app', incarnation: 'i', rev },
    records: [
      { entity: 'registry_org', id: '1', body: { org_id: 1, slug: 'one', org_uuid: 'u1', state: 'active',
        state_reason: null, unavailable_step: null, attempts: 0, report_path: null } },
      { entity: 'registry_org', id: '2', body: { org_id: 2, slug: 'two', org_uuid: 'u2', state: 'active',
        state_reason: null, unavailable_step: null, attempts: 0, report_path: null } },
      ...extra,
    ],
  })
  const copy = {
    type: 'app_snapshot', epoch, seq: 1, registry: mkReg(1),
    summaries: {
      '1': { type: 'org_summary', epoch, seq: 1, org_id: 1, org_uuid: 'u1', incarnation: 'i', rev: 1,
        body: { name: 'One', nodes: 2, live: 2, created: null, net_slug: null, cost_usd_total: 1 } },
      '2': { type: 'org_summary', epoch, seq: 1, org_id: 2, org_uuid: 'u2', incarnation: 'i', rev: 1,
        body: { name: 'Two', nodes: 3, live: 3, created: null, net_slug: null, cost_usd_total: 2 } },
    },
    notices: {},
    runtime: { values: { usage_peek: { epoch, seq: 1, value: { v: 1 } } }, orgs: { '2': { epoch, seq: 1, working: 1 } } },
  }
  globals.WebSocket = Socket
  globals.fetch = async () => ({ ok: true, headers: new Headers(), json: async () => copy })

  const sampleTree = {
    slug: 'one', name: 'One', tiers: {},
    roots: [{ id: 'a', tier: 'opus', state: 'live', busy: false, children: [] } as unknown as TreeNode],
  } as unknown as TreePayload

  let notifRenders = 0, closedOrgRenders = 0, openOrgRenders = 0, activityRenders = 0
  let lastClosedOrgs: { slug: string; working?: number }[] = []
  let lastOpenOrgs: { slug: string; working?: number }[] = []
  function NotifHost() { notifRenders++; useNativeNotifications(() => {}, true); return <i /> }
  function ClosedOrgsHost() { closedOrgRenders++; lastClosedOrgs = useOrgStatus({ active: false }).orgs; return <i /> }
  function OpenOrgsHost() { openOrgRenders++; lastOpenOrgs = useOrgStatus({ active: true }).orgs; return <i /> }
  function ActivityHost() {
    activityRenders++
    const Comp = ActiveAgentSummary as unknown as (p: { tree: TreePayload; liveOtherOrgs?: boolean }) => React.JSX.Element
    return <Comp tree={sampleTree} liveOtherOrgs />
  }

  let mounted: Awaited<ReturnType<typeof mountView>> | undefined
  try {
    mounted = await mountView(<><NotifHost /><ClosedOrgsHost /><OpenOrgsHost /><ActivityHost /></>, el => el)
    await flush(10)
    const socket = sockets[0]!
    await inAct(() => socket.frame(copy))
    await flush(15)
    assert.match(mounted.el.querySelector('.agents')?.getAttribute('title') ?? '', /Two: 1/,
      'positive control: ActiveAgentSummary initially shows other org working count from live app feed')

    const n0 = notifRenders, c0 = closedOrgRenders, o0 = openOrgRenders, a0 = activityRenders
    let seq = 1

    // 1. Value frames (usage_peek) must re-render NONE of the four
    for (let i = 0; i < 4; i++) {
      await inAct(() => socket.frame({ type: 'app_runtime', epoch, seq: ++seq,
        values: { usage_peek: { epoch, seq, value: { v: i + 2 } } } }))
    }
    await flush(5)
    assert.equal(notifRenders - n0, 0, 'usage_peek frames must not re-render useNativeNotifications host')
    assert.equal(closedOrgRenders - c0, 0, 'usage_peek frames must not re-render closed useOrgStatus host')
    assert.equal(openOrgRenders - o0, 0, 'usage_peek frames must not re-render open useOrgStatus host')
    assert.equal(activityRenders - a0, 0, 'usage_peek frames must not re-render ActiveAgentSummary')

    // 2. org_summary frames (name unchanged) & working on THIS org must NOT re-render notifications, closed orgs, or ActiveAgentSummary
    for (let i = 0; i < 4; i++) {
      await inAct(() => socket.frame({ type: 'org_summary', epoch, seq: ++seq, org_id: 2, org_uuid: 'u2',
        incarnation: 'i', rev: seq, body: { name: 'Two', nodes: 4 + i, live: 3, created: null, net_slug: null, cost_usd_total: 2 + i } }))
      await inAct(() => socket.frame({ type: 'app_runtime', epoch, seq: ++seq,
        orgs: { '1': { epoch, seq, working: i + 1 } } }))
    }
    await flush(5)
    assert.equal(notifRenders - n0, 0, 'summary and working frames must not re-render useNativeNotifications host')
    assert.equal(closedOrgRenders - c0, 0, 'summary and working frames must not re-render closed useOrgStatus host')
    assert.equal(activityRenders - a0, 0, 'unchanged-name summaries and own-org working must not re-render ActiveAgentSummary')
    assert.ok(openOrgRenders - o0 >= 1, 'positive control: open org list still updates on summary/working frames')

    // 3. org_notices frames must NOT re-render closed OR open useOrgStatus OR ActiveAgentSummary, while waking notifications
    const oBeforeNotices = openOrgRenders
    for (let i = 0; i < 3; i++) {
      await inAct(() => socket.frame({ type: 'org_notices', epoch, seq: ++seq, org_id: 2, org_uuid: 'u2',
        incarnation: 'i', rev: seq, notices: [{ id: `q${i}`, org: 'two', kind: 'question', title: 'hi', body: 'b' }] }))
    }
    await flush(5)
    assert.equal(closedOrgRenders - c0, 0, 'org_notices frames must not re-render closed useOrgStatus host')
    assert.equal(openOrgRenders - oBeforeNotices, 0, 'org_notices frames must not re-render open useOrgStatus host')
    assert.equal(activityRenders - a0, 0, 'org_notices frames must not re-render ActiveAgentSummary')
    assert.ok(notifRenders - n0 >= 1, 'positive control: org_notices still updates useNativeNotifications')

    // 4. Another org's working count change updates ActiveAgentSummary WITHOUT re-rendering closed useOrgStatus or notifications
    const nBeforeW = notifRenders
    await inAct(() => socket.frame({ type: 'app_runtime', epoch, seq: ++seq,
      orgs: { '2': { epoch, seq, working: 4 } } }))
    await flush(5)
    assert.equal(closedOrgRenders - c0, 0, 'other-org working change must not re-render closed useOrgStatus host')
    assert.equal(notifRenders - nBeforeW, 0, 'other-org working change must not re-render useNativeNotifications host')
    assert.match(mounted.el.querySelector('.agents')?.getAttribute('title') ?? '', /Two: 4/,
      'positive control: ActiveAgentSummary reflects updated other-org working count')

    // 5. Registry change still updates closed useOrgStatus host
    await inAct(() => socket.frame(mkReg(2, [
      { entity: 'registry_org', id: '3', body: { org_id: 3, slug: 'three', org_uuid: 'u3', state: 'active',
        state_reason: null, unavailable_step: null, attempts: 0, report_path: null } },
    ])))
    await flush(5)
    assert.ok(closedOrgRenders - c0 >= 1, 'positive control: registry change still updates closed useOrgStatus host')
    assert.deepEqual(lastClosedOrgs.map(o => o.slug).sort(), ['one', 'three', 'two'])
    assert.equal(lastOpenOrgs.length, 3)
  } finally {
    await mounted?.unmount()
    globals.fetch = saved.fetch; globals.WebSocket = saved.WebSocket
    Object.defineProperty(window, 'orgtreeDesktop', { configurable: true, value: undefined })
  }
})

test('AK3 App.tsx isolates usage peeks and native notifications out of App; notifications and orgstatus drop global useAppFeed', () => {
  const root = path.resolve(process.cwd(), 'src')
  const notifSrc = fs.readFileSync(path.join(root, 'notifications.ts'), 'utf8')
  const orgStatusSrc = fs.readFileSync(path.join(root, 'orgstatus.ts'), 'utf8')
  const appSrc = fs.readFileSync(path.join(root, 'App.tsx'), 'utf8')
  assert.doesNotMatch(notifSrc, /\buseAppFeed\b/, 'notifications.ts must use a narrow notices subscription, not global useAppFeed')
  assert.doesNotMatch(orgStatusSrc, /\buseAppFeed\b/, 'orgstatus.ts must use a narrow orgs subscription, not global useAppFeed')
  // Extract App function body up to first top-level export/function after `export function App(`
  const appStart = appSrc.indexOf('export default function App(')
  assert.ok(appStart > 0, 'App component found')
  const appTail = appSrc.slice(appStart)
  const nextTop = appTail.search(/\n(?:export )?(?:function|const) [A-Z]/)
  const appBody = nextTop > 0 ? appTail.slice(0, nextTop) : appTail
  assert.doesNotMatch(appBody, /useAppRead\(['"](?:usage_peek|codex_usage_peek|antigravity_usage_peek|openrouter_usage_peek|muse_usage_peek)['"]/,
    'App() itself must not subscribe directly to usage_peek keys; isolate them in UsageButton')
  assert.doesNotMatch(appBody, /\buseNativeNotifications\(/,
    'App() itself must not call useNativeNotifications directly; isolate it in a leaf bridge component')
})
