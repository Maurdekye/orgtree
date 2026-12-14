// agentusage.test.tsx — per-agent and per-project Usage tab in settings
// (Orgtree 4.13.0, @ticket:orgtree/per-agent-usage-tracking-a-usage-history-graph-p).
//
// Run:  cd apps/desktop/renderer && node tests/run.mjs agentusage

import { flush, inAct, mountView } from './harness'
import test from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import path from 'node:path'
import { agentSettingsTabs, DraftScopeModal, NodeConfig } from '../src/canvas/modals'
import type { CanvasNode } from '../src/canvas/shared'
import type { TreePayload } from '../src/types'

declare const __SRC_DIR__: string

const H = 3_600_000
const NOW = Date.parse('2026-12-14T12:00:00Z')
const iso = (t: number) => new Date(t).toISOString()
const noop = () => {}

const makeAgent = (over: Partial<CanvasNode> = {}): CanvasNode => ({
  id: 'coder', title: 'coder', kind: 'agent', state: 'live', tier: 'opus', model_id: 'claude-opus-4-6',
  seat: 5, grant: 2, free: 2, scope: { tools: { bash: true, web: true, edit: true, subagents: true, mcp: ['*'] }, add_dirs: [] },
  charter: 'Build features.', team_charter: '', children: [], lineage: [], turns: [], audiences_held: [],
  mail_pending: 0, last_status: null, occupancy: 0, context_window: 200000, busy: false, activity: null,
  ...over,
} as unknown as CanvasNode)

const makeProject = (over: Partial<CanvasNode> = {}): CanvasNode => ({
  id: 'core-team', title: 'core-team', kind: 'project', state: 'live', tier: 'project', model_id: '',
  seat: 0, grant: 0, free: 0, scope: { tools: {}, add_dirs: [] }, charter: 'Core platform team.',
  children: [makeAgent()], lineage: [], turns: [], audiences_held: [], mail_pending: 0,
  last_status: null, occupancy: 0, context_window: 0, busy: false, activity: null,
  ...over,
} as unknown as CanvasNode)

const makeTree = (roots: CanvasNode[]): TreePayload => ({
  slug: 'acme', roots, watchdogs: [], slot_leases: [], dirs: [], tiers: { opus: 5, sonnet: 2, haiku: 1 },
} as unknown as TreePayload)

const richPayload = (over: Record<string, unknown> = {}) => ({
  node: 'coder',
  node_kind: 'agent',
  member_count: 1,
  members_truncated: false,
  range: '7d',
  since: iso(NOW - 7 * 24 * H),
  until: iso(NOW),
  bucket_s: 2400,
  oldest: iso(NOW - 14 * 24 * H),
  latest: iso(NOW - H),
  filters: {
    models: ['claude-opus-4-6', 'claude-sonnet-4-6'],
    accounts: [
      { id: 'claude/primary', label: 'a@example.test', provider: 'claude' },
      { id: 'claude-5', label: 'b@example.test', provider: 'claude' },
    ],
  },
  buckets: [
    {
      t0: iso(NOW - 6 * H), t1: iso(NOW - 6 * H + 2400_000),
      turns: 2, keepalives: 1, errors: 0, killed: 0,
      input_tokens: 8000, cache_read: 120000, cache_write: 4000, output_tokens: 3000, total_tokens: 135000,
      cost_usd: 1.4, known_cost_turns: 3, unknown_cost_turns: 0, ms: 24000,
    },
    {
      t0: iso(NOW - 2 * H), t1: iso(NOW - 2 * H + 2400_000),
      turns: 3, keepalives: 0, errors: 1, killed: 1,
      input_tokens: 12000, cache_read: 280000, cache_write: 6000, output_tokens: 5000, total_tokens: 303000,
      cost_usd: 2.1, known_cost_turns: 2, unknown_cost_turns: 0, ms: 36000,
    },
  ],
  totals: {
    turns: 5, keepalives: 1, errors: 1, killed: 1,
    input_tokens: 20000, cache_read: 400000, cache_write: 10000, output_tokens: 8000, total_tokens: 438000,
    cost_usd: 3.5, known_cost_turns: 5, unknown_cost_turns: 0,
    cost_sources: ['cli'], estimated_cost_turns: 0,
    ms: 60000, ms_turns: 4,
    agent_cost_usd_total: 4.2, turns_cost_usd_total: 3.5,
    cost_unknown: false,
  },
  account_shares: [
    {
      account: 'claude/primary', account_label: 'a@example.test', provider: 'claude', pool: 'default',
      method: 'cost', share_pct: 42.5, agent_turns: 5, total_turns: 12,
      points: [
        { t0: iso(NOW - 6 * H), t1: iso(NOW - 5 * H), share_pct: 35.0, agent_weight: 1.4, total_weight: 4.0 },
        { t0: iso(NOW - 2 * H), t1: iso(NOW - 1 * H), share_pct: 50.0, agent_weight: 2.1, total_weight: 4.2 },
      ],
      window_delta: { window: 'weekly', label: 'Weekly', account_delta_pts: 20.0, est_agent_pts: 8.5 },
    },
  ],
  ...over,
})

const jsonResp = (body: unknown, status = 200) =>
  new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } })

const withWidth = async <T,>(fn: () => Promise<T>): Promise<T> => {
  const proto = (globalThis as unknown as { HTMLElement: { prototype: object } }).HTMLElement.prototype
  Object.defineProperty(proto, 'clientWidth', { configurable: true, get: () => 820 })
  try { return await fn() } finally { delete (proto as Record<string, unknown>).clientWidth }
}

function installUsageFetch(
  t: { after: (fn: () => void) => void },
  usageHandler: (url: string) => Promise<Response> | Response,
) {
  const prev = globalThis.fetch
  const seen: string[] = []
  globalThis.fetch = (async (input: RequestInfo | URL) => {
    const url = String(input)
    seen.push(url)
    if (url.includes('/usage-history')) return usageHandler(url)
    if (url.includes('/history')) return jsonResp({ items: [] })
    if (url.includes('/mcp-servers')) return jsonResp({ servers: [] })
    if (url.includes('/accounts')) return jsonResp({ accounts: [] })
    if (url.includes('/harnesses')) return jsonResp({ harnesses: [] })
    if (url.includes('/host')) return jsonResp({ os: 'windows' })
    return jsonResp({})
  }) as typeof fetch
  t.after(() => { globalThis.fetch = prev })
  return seen
}

const findTab = (el: HTMLElement, label: string): HTMLButtonElement | null =>
  ([...el.querySelectorAll<HTMLButtonElement>('[role="tab"]')].find(b => b.textContent?.trim() === label)) ?? null

test('§1.1 agentSettingsTabs places Usage directly left of Activity and preserves Activity left of History', () => {
  assert.deepEqual(
    agentSettingsTabs(true).map(t => t.label),
    ['General', 'Model', 'Scope', 'Tools', 'Usage', 'Activity', 'History'],
  )
  assert.deepEqual(
    agentSettingsTabs(true).map(t => t.id),
    ['charter', 'model', 'scope', 'tools', 'usage', 'states', 'history'],
  )
  assert.deepEqual(
    agentSettingsTabs(false).map(t => t.label),
    ['General', 'Model', 'Scope', 'Tools', 'Usage', 'Activity'],
  )
})

test('§1.2 live agent Usage tab lazy-loads on click, preserves unsaved General edits, and is found by SettingsSearch', async t => {
  const seen = installUsageFetch(t, () => jsonResp(richPayload()))
  const node = makeAgent()
  const tree = makeTree([node])
  const map = new Map([[node.id, node]])
  const view = await mountView(
    <NodeConfig node={node} map={map} tree={tree} slug="acme" op={async () => ({})} toast={noop} close={noop} />,
    el => el,
  )
  t.after(() => view.unmount())
  await inAct(async () => { await flush(4) })

  assert.equal(seen.some(u => u.includes('/usage-history')), false, 'must not fetch usage history before Usage tab opens')
  const usageTab = findTab(view.el, 'Usage')
  assert.equal(usageTab !== null, true, 'Usage tab renders on live AgentConfig')

  // Edit instructions on General before switching to Usage and back.
  const box = view.el.querySelector<HTMLTextAreaElement>('textarea.charterbox')!
  await inAct(async () => {
    Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, 'value')!.set!.call(box, 'Unsaved charter edit')
    box.dispatchEvent(new Event('input', { bubbles: true }))
    await flush(2)
  })

  await inAct(async () => { usageTab!.click(); await flush(6) })
  assert.equal(seen.some(u => u.includes('/api/orgs/acme/nodes/coder/usage-history?range=7d')), true,
    `expected usage-history fetch, saw: ${seen.join(', ')}`)

  const generalTab = findTab(view.el, 'General')!
  await inAct(async () => { generalTab.click(); await flush(2) })
  assert.equal(box.value, 'Unsaved charter edit', 'switching to Usage and back must preserve unsaved General edits')

  // SettingsSearch finds "Usage" and selects the Usage tab.
  const search = view.el.querySelector<HTMLInputElement>('input.set-search-input, input[aria-label="Search agent settings"]')!
  assert.equal(search !== null, true, 'AgentConfig exposes SettingsSearch')
  await inAct(async () => {
    Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value')!.set!.call(search, 'Usage')
    search.dispatchEvent(new Event('input', { bubbles: true }))
    await flush(4)
  })
  const hit = [...view.el.querySelectorAll<HTMLElement>('[role="option"]')].find(o => /Usage/i.test(o.textContent ?? ''))
  assert.equal(hit !== undefined, true, 'SettingsSearch lists the Usage tab as a result')
  await inAct(async () => { hit!.click(); await flush(4) })
  assert.equal(findTab(view.el, 'Usage')?.getAttribute('aria-selected'), 'true')
})

test('§1.3 archived agent and project settings show Usage tab; draft pre-hire agent omits it', async t => {
  const seen = installUsageFetch(t, (url) => {
    if (url.includes('/nodes/core-team/')) {
      return jsonResp(richPayload({ node: 'core-team', node_kind: 'project', member_count: 3, members_truncated: false }))
    }
    return jsonResp(richPayload({ node: 'old-coder' }))
  })

  // Archived agent
  const arch = makeAgent({ id: 'old-coder', title: 'old-coder', state: 'archived' })
  const archView = await mountView(
    <NodeConfig node={arch} map={new Map([[arch.id, arch]])} tree={makeTree([arch])} slug="acme" op={async () => ({})} toast={noop} close={noop} />,
    el => el,
  )
  t.after(() => archView.unmount())
  await inAct(async () => { await flush(3) })
  const archTab = findTab(archView.el, 'Usage')
  assert.equal(archTab !== null, true, 'archived agent exposes Usage tab')
  await inAct(async () => { archTab!.click(); await flush(6) })
  assert.equal(seen.some(u => u.includes('/nodes/old-coder/usage-history')), true)

  // Project settings (Q4)
  const proj = makeProject()
  const projView = await mountView(
    <NodeConfig node={proj} map={new Map([[proj.id, proj]])} tree={makeTree([proj])} slug="acme" op={async () => ({})} toast={noop} close={noop} />,
    el => el,
  )
  t.after(() => projView.unmount())
  await inAct(async () => { await flush(3) })
  const projTabs = [...projView.el.querySelectorAll<HTMLButtonElement>('[role="tab"]')].map(b => b.textContent?.trim())
  assert.deepEqual(projTabs, ['General', 'Usage'])
  await inAct(async () => { findTab(projView.el, 'Usage')!.click(); await flush(6) })
  assert.match(projView.el.textContent ?? '', /Sum of 3 current members/)

  // Draft pre-hire agent: no Usage tab
  const draftView = await mountView(
    <DraftScopeModal draft={{ parent: null, tier: 'opus' }} map={new Map()} tree={makeTree([])}
      onSave={noop} close={noop} accounts={[]} />,
    el => el,
  )
  t.after(() => draftView.unmount())
  await inAct(async () => { await flush(3) })
  assert.equal(findTab(draftView.el, 'Usage'), null, 'DraftScopeModal must not include Usage tab')
})

test('§2 shared chart theme tokens (--uh-series, --uh-future) and zero extra tab padding in styles.css', () => {
  const css = readFileSync(path.join(__SRC_DIR__, 'styles.css'), 'utf8').replace(/\r\n/g, '\n')
  assert.match(css, /\.uh-root\s*\{[^}]*--uh-series:\s*#3987e5[^}]*--uh-future:/, 'dark .uh-root defines --uh-series and --uh-future')
  assert.match(css, /:root:is\(\.contrast-light,\s*\.contrast-solarized-light\)\s*\.uh-root\s*\{[^}]*--uh-series:\s*#2a78d6[^}]*--uh-future:/,
    'light .uh-root defines --uh-series and --uh-future')
  assert.match(css, /\.settings\.cfg\s+\.agent-history-tab\s+\.agent-usage\s*\{[^}]*padding:\s*0/,
    'agent-usage body adds zero padding on top of the panel inset')
})

test('§3.1 four metric cards, Per bucket default vs Cumulative projection slider, period dimming, and filters', async t => {
  let hold24h: (() => void) | null = null
  const seen = installUsageFetch(t, (url) => {
    if (url.includes('range=24h')) {
      return new Promise<Response>(resolve => {
        hold24h = () => resolve(jsonResp(richPayload({ range: '24h', bucket_s: 300 })))
      })
    }
    return jsonResp(richPayload())
  })
  await withWidth(async () => {
    const node = makeAgent()
    const view = await mountView(
      <NodeConfig node={node} map={new Map([[node.id, node]])} tree={makeTree([node])} slug="acme" op={async () => ({})} toast={noop} close={noop} />,
      el => el,
    )
    t.after(() => view.unmount())
    await inAct(async () => { findTab(view.el, 'Usage')!.click(); await flush(6) })

    const root = view.el.querySelector<HTMLElement>('.agent-usage.uh-root')
    assert.equal(root !== null, true, 'AgentUsageView wears .agent-usage.uh-root')

    // All 4 metric cards render
    const titles = [...view.el.querySelectorAll('.agent-usage .uh-title')].map(el => el.textContent?.trim())
    assert.equal(titles.includes('Tokens'), true, `missing Tokens card: ${titles.join(', ')}`)
    assert.equal(titles.includes('Cost (USD)'), true, `missing Cost (USD) card: ${titles.join(', ')}`)
    assert.equal(titles.includes('Turn time'), true, `missing Turn time card: ${titles.join(', ')}`)
    assert.equal(titles.some(x => x?.startsWith('Account share')), true, `missing Account share card: ${titles.join(', ')}`)

    // Historical keepalive drift footnote & window delta note
    const text = view.el.textContent ?? ''
    assert.match(text, /keepalive/i, 'Cost card notes historical keepalive drift when lifetime > turns')
    assert.match(text, /Weekly/, 'Account share card shows estimated window delta callout')

    // Default mode is Per bucket (no Projected ahead slider)
    assert.equal(view.el.querySelector('.agent-usage input[type="range"]'), null, 'Per bucket hides Projected ahead slider')
    const cumBtn = [...view.el.querySelectorAll<HTMLButtonElement>('.agent-usage [aria-label="chart mode"] button')]
      .find(b => b.textContent?.trim() === 'Cumulative')
    assert.equal(cumBtn !== undefined, true, 'mode toggle includes Cumulative')
    await inAct(async () => { cumBtn!.click(); await flush(4) })
    assert.equal(view.el.querySelector('.agent-usage input[type="range"]') !== null, true, 'Cumulative reveals Projected ahead slider')
    assert.equal(view.el.querySelector('.agent-usage path.uh-line') !== null, true, 'Cumulative draws solid line')
    assert.equal(view.el.querySelector('.agent-usage rect.uh-future') !== null, true, 'Cumulative draws shaded future pane')

    // Token-class selector inside Tokens card
    const tokSelect = view.el.querySelector<HTMLSelectElement>('.agent-usage select[aria-label="Token class"]')
    assert.equal(tokSelect !== null, true, 'Tokens card has Token class selector')
    assert.deepEqual([...tokSelect!.options].map(o => o.textContent), ['Total', 'Output', 'Uncached input', 'Cache read', 'Cache write'])

    // Period switch dims in place without blanking cards
    const cardsBefore = view.el.querySelector('.agent-usage .uh-card')
    const btn24h = [...view.el.querySelectorAll<HTMLButtonElement>('.agent-usage [aria-label="period"] button')][0]!
    await inAct(async () => { btn24h.click(); await flush(4) })
    assert.equal(view.el.querySelector('.agent-usage .uh-card') === cardsBefore, true, 'cards stay mounted during period switch')
    assert.equal(view.el.querySelector('.agent-usage .uh-account.busy, .agent-usage .agent-usage-body.busy') !== null, true, 'cards dim in place')
    await inAct(async () => { hold24h?.(); await flush(6) })
    assert.equal(view.el.querySelector('.agent-usage .busy'), null, 'busy dim clears once 24h arrives')

    // Model filter re-queries with model=
    const modelSel = view.el.querySelector<HTMLSelectElement>('.agent-usage select[aria-label="Model"]')!
    assert.equal(modelSel !== null, true, 'Model filter shown when >1 model')
    await inAct(async () => {
      Object.getOwnPropertyDescriptor(window.HTMLSelectElement.prototype, 'value')!.set!.call(modelSel, 'claude-sonnet-4-6')
      modelSel.dispatchEvent(new Event('change', { bubbles: true }))
      await flush(6)
    })
    assert.equal(seen.some(u => u.includes('model=claude-sonnet-4-6')), true, `expected model filter query, saw ${seen.join(', ')}`)
  })
})

test('§3.2 unknown cost is never drawn as $0; empty, idle-in-period, older-engine 404, and CSV/JSONL exports', async t => {
  // 1. All-unknown cost (Muse)
  installUsageFetch(t, () => jsonResp(richPayload({
    buckets: [{
      t0: iso(NOW - 2 * H), t1: iso(NOW - H), turns: 2, keepalives: 0, errors: 0, killed: 0,
      input_tokens: 2000, cache_read: 0, cache_write: 0, output_tokens: 600, total_tokens: 2600,
      cost_usd: null, known_cost_turns: 0, unknown_cost_turns: 2, ms: 9000,
    }],
    totals: {
      turns: 2, keepalives: 0, errors: 0, killed: 0,
      input_tokens: 2000, cache_read: 0, cache_write: 0, output_tokens: 600, total_tokens: 2600,
      cost_usd: null, known_cost_turns: 0, unknown_cost_turns: 2,
      cost_sources: ['unknown'], estimated_cost_turns: 0, ms: 9000, ms_turns: 2,
      agent_cost_usd_total: 0, turns_cost_usd_total: 0, cost_unknown: true,
    },
    account_shares: [],
  })))
  const node = makeAgent({ id: 'muse-1', tier: 'wonder' })
  const view = await mountView(
    <NodeConfig node={node} map={new Map([[node.id, node]])} tree={makeTree([node])} slug="acme" op={async () => ({})} toast={noop} close={noop} />,
    el => el,
  )
  t.after(() => view.unmount())
  await inAct(async () => { findTab(view.el, 'Usage')!.click(); await flush(6) })
  const costCard = [...view.el.querySelectorAll('.agent-usage .uh-card')].find(c => c.querySelector('.uh-title')?.textContent?.trim() === 'Cost (USD)')
  assert.equal(costCard !== undefined, true, 'Cost card present')
  assert.match(costCard!.textContent ?? '', /Cost is not published for this provider.*never as \$0/i)
  assert.equal(costCard!.querySelector('svg'), null, 'no SVG drawn for unknown-only cost')

  // CSV / JSONL export on Tokens card downloads real Blob
  const downloads: { name: string; text: string }[] = []
  const origCreate = window.URL.createObjectURL
  const origRevoke = window.URL.revokeObjectURL
  const origClick = window.HTMLAnchorElement.prototype.click
  const blobs = new Map<string, Blob>()
  window.URL.createObjectURL = (b: Blob | MediaSource) => {
    const u = `blob:test-${blobs.size + 1}`; blobs.set(u, b as Blob); return u
  }
  window.URL.revokeObjectURL = noop
  window.HTMLAnchorElement.prototype.click = function (this: HTMLAnchorElement) {
    const b = blobs.get(this.href)
    if (b) downloads.push({ name: this.download, text: '' })
  }
  try {
    const csvBtn = view.el.querySelector<HTMLButtonElement>('.agent-usage .uh-export-btn')!
    assert.equal(csvBtn !== null, true, 'export button present')
    await inAct(async () => { csvBtn.click(); await flush(2) })
    assert.equal(downloads.length, 1, 'clicking CSV downloads one file')
    assert.match(downloads[0]!.name, /\.csv$/)
    const content = await blobs.get('blob:test-1')!.text()
    assert.match(content, /timestamp/)
  } finally {
    window.URL.createObjectURL = origCreate
    window.URL.revokeObjectURL = origRevoke
    window.HTMLAnchorElement.prototype.click = origClick
  }
  await view.unmount()

  // 2. Empty (never ran a turn)
  installUsageFetch(t, () => jsonResp(richPayload({
    oldest: null, latest: null, buckets: [], account_shares: [],
    filters: { models: [], accounts: [] },
    totals: {
      turns: 0, keepalives: 0, errors: 0, killed: 0,
      input_tokens: 0, cache_read: 0, cache_write: 0, output_tokens: 0, total_tokens: 0,
      cost_usd: null, known_cost_turns: 0, unknown_cost_turns: 0, cost_sources: [],
      estimated_cost_turns: 0, ms: 0, ms_turns: 0, agent_cost_usd_total: 0, turns_cost_usd_total: 0, cost_unknown: false,
    },
  })))
  const vEmpty = await mountView(
    <NodeConfig node={node} map={new Map([[node.id, node]])} tree={makeTree([node])} slug="acme" op={async () => ({})} toast={noop} close={noop} />,
    el => el,
  )
  t.after(() => vEmpty.unmount())
  await inAct(async () => { findTab(vEmpty.el, 'Usage')!.click(); await flush(6) })
  assert.match(vEmpty.el.textContent ?? '', /No usage recorded yet/i)
  await vEmpty.unmount()

  // 3. Older remote engine 404
  installUsageFetch(t, () => new Response('no UI bundle configured', { status: 404 }))
  const v404 = await mountView(
    <NodeConfig node={node} map={new Map([[node.id, node]])} tree={makeTree([node])} slug="acme" op={async () => ({})} toast={noop} close={noop} />,
    el => el,
  )
  t.after(() => v404.unmount())
  await inAct(async () => { findTab(v404.el, 'Usage')!.click(); await flush(6) })
  assert.match(v404.el.textContent ?? '', /requires Orgtree 4\.13\.0 or later/i)
})
