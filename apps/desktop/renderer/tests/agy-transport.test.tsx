// agy-transport.test.tsx — Antigravity transport UI (App settings -> Runtime,
// Agent settings -> Model tab per-agent override, RecordOverlay runtime fields,
// and Desk active transport / fallback badge).
//
// Run: cd apps/desktop/renderer && node tests/run.mjs agy-transport

import { FakeServer, flush, inAct, installFetch, mountView, realClock, useFakeClock } from './harness'
import test from 'node:test'
import type { TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { RecordOverlay, agentRuntimeFields } from '../src/recordoverlay'
import { AccountsPanel } from '../src/canvas/accounts'
import { NodeConfig } from '../src/canvas/modals'
import { DeskChat } from '../src/canvas/desk'
import { USER } from '../src/canvas/shared'
import type { CanvasNode } from '../src/canvas/shared'
import { resetConvos } from '../src/convo'
import type { AccountsPayload, OpRequest, OpResult, ProviderInfo, TreePayload } from '../src/types'

const noop = () => {}

const ACCOUNTS: AccountsPayload = {
  version: 2,
  primary: { id: 'primary', signed_in: true, email: 'user@example.test' },
  keys: [],
  assignments: {},
  accounts: [],
} as unknown as AccountsPayload

const prov = (id: 'claude' | 'openai' | 'google', label: string): ProviderInfo => ({
  id,
  label,
  cli: `${label} CLI`,
  tiers: id === 'google' ? [
    { tier: 'hydrogen', provider: 'google', seat: 1, model: 'gemini-4-hydrogen', letter: 'H', name: 'Hydrogen' },
    { tier: 'neon', provider: 'google', seat: 3, model: 'gemini-4-neon', letter: 'N', name: 'Neon' },
    { tier: 'agy-sonnet', provider: 'google', seat: 2, model: 'claude-sonnet-5-5', letter: 'S', name: 'Sonnet' },
  ] : [],
  status: { installed: true, connected: true, kind: 'native' },
  hire_enabled: true,
  user_enabled: true,
  reason: null,
})

function makeNode(tier: string, extra: Record<string, unknown> = {}): CanvasNode {
  return {
    id: 'agent',
    title: 'agent',
    state: 'live',
    tier,
    model_id: tier,
    generation: 1,
    parent: USER,
    children: [],
    seat: 1,
    grant: 10,
    free: 10,
    scope: {
      permission_mode: 'acceptEdits',
      add_dirs: [],
      tools: { bash: true, web: true, edit: true, subagents: true, mcp: [] },
      org_visibility: 'team',
    },
    charter: '',
    team_charter: '',
    turns: [],
    audiences_held: [],
    ...extra,
  } as unknown as CanvasNode
}

function makeTree(extra: Partial<TreePayload> = {}): TreePayload {
  return {
    slug: 'org',
    dirs: [],
    tiers: { opus: 5, sol: 5, hydrogen: 1, neon: 3, 'agy-sonnet': 2 },
    max_top_grant: 100,
    default_effort: '',
    effort_default: 'high',
    cascade_hire: true,
    ...extra,
  } as unknown as TreePayload
}

test('§1 RecordOverlay keeps agy_transport and agy_transport_fallback_reason live runtime fields', () => {
  assert.equal(agentRuntimeFields.has('agy_transport'), true, 'agentRuntimeFields includes agy_transport')
  assert.equal(agentRuntimeFields.has('agy_transport_fallback_reason'), true, 'agentRuntimeFields includes agy_transport_fallback_reason')
  const id = { org_uuid: 'u1', incarnation: 1 }
  const next = new RecordOverlay(id).receive({
    type: 'agent_runtime',
    org_uuid: 'u1',
    incarnation: 1,
    epoch: 'e1',
    seq: 1,
    full: true,
    agents: {
      agent: {
        epoch: 'e1',
        seq: 1,
        agy_transport: 'stream-json',
        agy_transport_fallback_reason: 'CLI 1.5.29 < 1.5.30',
      },
    },
  }, true)
  const val = next.values.get('agent')
  assert.equal(val?.agy_transport, 'stream-json')
  assert.equal(val?.agy_transport_fallback_reason, 'CLI 1.5.29 < 1.5.30')
})

test('§2 App settings -> Runtime defaults Antigravity transport to ACP beside antigravity_claude_enabled and saves via PUT', async (t: TestContext) => {
  localStorage.clear()
  const prevFetch = globalThis.fetch
  const seen: { method: string; path: string; body: unknown }[] = []
  let transport: 'stream-json' | 'acp' | undefined = undefined
  globalThis.fetch = ((url: string, init?: RequestInit) => {
    const pathname = new URL(String(url), 'http://localhost').pathname
    const method = init?.method ?? 'GET'
    const body = init?.body ? JSON.parse(String(init.body)) : null
    seen.push({ method, path: pathname, body })
    if (pathname === '/api/app-settings/runtime' && method === 'PUT') {
      if (body?.antigravity_transport) transport = body.antigravity_transport
    }
    const payload = pathname === '/api/accounts' ? ACCOUNTS
      : pathname === '/api/providers' ? { providers: [prov('claude', 'Claude'), prov('openai', 'Codex'), prov('google', 'Antigravity')] }
      : pathname === '/api/app-settings/runtime' ? {
        warming_enabled: true,
        working_checkups_enabled: true,
        wait_for_mcp_tools_enabled: false,
        antigravity_claude_enabled: false,
        ...(transport ? { antigravity_transport: transport } : {}),
      } : {}
    return Promise.resolve(new Response(JSON.stringify(payload), { status: 200, headers: { 'Content-Type': 'application/json' } }))
  }) as typeof fetch
  t.after(() => { globalThis.fetch = prevFetch; localStorage.clear() })

  const view = await mountView(<AccountsPanel toast={noop} close={noop} />, el => el)
  t.after(() => view.unmount())
  await inAct(async () => { await flush(10) })

  const runtimeTab = [...view.el.querySelectorAll<HTMLButtonElement>('[role="tab"]')]
    .find(b => b.textContent?.includes('Runtime'))!
  await inAct(async () => { runtimeTab.click(); await flush(5) })

  const sel = view.el.querySelector<HTMLSelectElement>('select[aria-label="Antigravity transport"]')
  assert.ok(sel, 'Runtime tab renders Antigravity transport selector')
  assert.equal(sel!.value, 'acp', 'unset runtime antigravity_transport defaults to acp')
  const acpOpt = [...sel!.options].find(o => o.value === 'acp')
  const sjOpt = [...sel!.options].find(o => o.value === 'stream-json')
  assert.match(acpOpt?.textContent ?? '', /ACP.*default/i, 'ACP option is labelled as default')
  assert.doesNotMatch(sjOpt?.textContent ?? '', /default/i, 'Stream JSON option is not labelled as default')
  const group = sel!.closest('.set-group')
  assert.ok(group?.querySelector('input[aria-label="Enable Claude Sonnet 5.5 and Opus 5.5 through Antigravity"]'),
    'Antigravity transport selector sits beside antigravity_claude_enabled')

  await inAct(async () => {
    sel!.value = 'stream-json'
    sel!.dispatchEvent(new Event('change', { bubbles: true }))
    await flush(10)
  })
  assert.equal(sel!.value, 'stream-json')
  assert.deepEqual(
    seen.find(r => r.method === 'PUT' && r.path === '/api/app-settings/runtime'),
    { method: 'PUT', path: '/api/app-settings/runtime', body: { antigravity_transport: 'stream-json' } },
  )
})

test('§3 Agent settings -> Model tab renders per-agent Antigravity transport override for Google seats under ACP default, respects Claude-on-AGY pin, and saves op/gesture', async (t: TestContext) => {
  useFakeClock()
  installFetch(new FakeServer())
  const inner = globalThis.fetch
  let appTransport: 'stream-json' | 'acp' | undefined = undefined
  const gestures: Record<string, unknown>[][] = []
  globalThis.fetch = ((url: string, init?: RequestInit) => {
    const u = new URL(String(url), 'http://localhost')
    if (u.pathname === '/api/app-settings/runtime') {
      return Promise.resolve(new Response(JSON.stringify({
        warming_enabled: true, working_checkups_enabled: true, wait_for_mcp_tools_enabled: false,
        ...(appTransport ? { antigravity_transport: appTransport } : {}),
      }), { status: 200, headers: { 'Content-Type': 'application/json' } }))
    }
    if (/\/gesture$/.test(u.pathname)) {
      gestures.push(JSON.parse(String(init?.body ?? '{}')).steps ?? [])
      return Promise.resolve(new Response(JSON.stringify({ results: [{}, {}] }), { status: 200, headers: { 'Content-Type': 'application/json' } }))
    }
    return inner(url, init)
  }) as typeof fetch
  t.after(() => { globalThis.fetch = inner; realClock() })

  const { act } = await import('react')
  const settle = async () => { await act(async () => { for (let i = 0; i < 6; i++) await Promise.resolve() }) }
  const mountConfig = async (tier: string, override?: string | null, treeExtra: Partial<TreePayload> = {}) => {
    const ops: OpRequest[] = []
    const nd = makeNode(tier, override !== undefined ? { antigravity_transport: override } : {})
    const v = await mountView(
      <NodeConfig node={nd} map={new Map([[nd.id, nd]])} tree={makeTree(treeExtra)} slug="org"
        op={x => { ops.push(x); return Promise.resolve({} as OpResult) }}
        toast={noop} codexProvider={prov('openai', 'Codex')}
        antigravityProvider={prov('google', 'Antigravity')} close={noop} />,
      el => el,
    )
    await settle()
    const sel = () => v.el.querySelector<HTMLSelectElement>('select[aria-label="Antigravity transport"]')
    const save = async () => {
      const btn = [...v.el.querySelectorAll<HTMLButtonElement>('button')].find(b => b.textContent?.trim() === 'Save')!
      await act(async () => { btn.click() })
      await settle()
    }
    return { v, ops, sel, save }
  }

  // Non-Antigravity seat: no row.
  const nonAgy = await mountConfig('opus')
  assert.equal(nonAgy.sel(), null, 'non-Antigravity seat has no Antigravity transport row')
  await nonAgy.v.unmount()

  // Gemini seat inheriting default ACP -> switch to stream-json override via legacy op.
  const gem = await mountConfig('neon', null)
  const sel = gem.sel()
  assert.ok(sel, 'Gemini seat renders Antigravity transport select')
  assert.equal(sel!.value, '')
  assert.match(sel!.options[0]?.textContent ?? '', /Follow app setting.*ACP/i)
  await act(async () => {
    sel!.value = 'stream-json'
    sel!.dispatchEvent(new Event('change', { bubbles: true }))
  })
  await settle()
  await gem.save()
  assert.deepEqual(
    gem.ops.filter(o => o.op === 'antigravity_transport'),
    [{ op: 'antigravity_transport', node: 'agent', transport: 'stream-json' }],
  )
  await gem.v.unmount()

  // Gemini seat with override='stream-json' + undo_history: untouched save sends no step; clearing sends null in gesture.
  appTransport = 'stream-json'
  const undoSame = await mountConfig('neon', 'stream-json', { undo_history: true } as Partial<TreePayload>)
  assert.equal(undoSame.sel()?.value, 'stream-json')
  assert.match(undoSame.sel()?.options[0]?.textContent ?? '', /Follow app setting.*Stream JSON/i)
  await undoSame.save()
  assert.equal(gestures.at(-1)?.some(s => s.op === 'antigravity_transport'), false, 'untouched save omits transport step')
  await undoSame.v.unmount()

  appTransport = 'acp'
  const undoClr = await mountConfig('neon', 'stream-json', { undo_history: true } as Partial<TreePayload>)
  await act(async () => {
    undoClr.sel()!.value = ''
    undoClr.sel()!.dispatchEvent(new Event('change', { bubbles: true }))
  })
  await settle()
  await undoClr.save()
  assert.deepEqual(
    gestures.at(-1)?.filter(s => s.op === 'antigravity_transport'),
    [{ op: 'antigravity_transport', node: 'agent', transport: null }],
  )
  await undoClr.v.unmount()

  // Claude-on-Antigravity seat under ACP default: ACP option disabled, hint explains Stream JSON pin.
  const claudeAgy = await mountConfig('agy-sonnet', null)
  const cSel = claudeAgy.sel()
  assert.ok(cSel, 'agy-sonnet renders row explaining stream-json pin')
  const acpOpt = [...cSel!.options].find(o => o.value === 'acp')
  assert.equal(acpOpt?.disabled, true, 'ACP option disabled on Claude-on-Antigravity tier')
  assert.match(cSel!.closest('.set-row')?.textContent ?? '', /Claude models through Antigravity/i)
  await claudeAgy.v.unmount()
})

test('§4 Desk header shows active Antigravity transport and fallback reason badge', async (t: TestContext) => {
  localStorage.clear()
  resetConvos()
  installFetch(new FakeServer())
  t.after(() => { resetConvos(); localStorage.clear() })

  const renderDesk = (extra: Record<string, unknown>) => {
    const nd = makeNode('neon', { busy: false, proc_live: true, ...extra })
    return <DeskChat node={nd} map={new Map([[nd.id, nd]])} op={async () => ({})} slug="demo" toast={noop} bare />
  }

  const view = await mountView(renderDesk({ agy_transport: null, agy_transport_fallback_reason: null }), el => el)
  t.after(() => view.unmount())
  assert.equal(view.el.querySelector('.agy-transport'), null, 'no badge when transport and fallback are null')

  await view.render(renderDesk({ agy_transport: 'acp', agy_transport_fallback_reason: null }))
  const acpBadge = view.el.querySelector<HTMLElement>('.cc-head-meta .badge.agy-transport.acp')
  assert.ok(acpBadge, 'ACP badge appears in desk meta row')
  assert.equal(acpBadge!.textContent, 'ACP')
  assert.equal(acpBadge!.getAttribute('data-agy-transport'), 'acp')
  assert.equal(acpBadge!.tabIndex, 0)

  await view.render(renderDesk({ agy_transport: 'stream-json', agy_transport_fallback_reason: null }))
  const sjBadge = view.el.querySelector<HTMLElement>('.cc-head-meta .badge.agy-transport')
  assert.ok(sjBadge, 'stream-json badge appears when live on stream-json')
  assert.equal(sjBadge!.textContent, 'stream-json')
  assert.equal(sjBadge!.getAttribute('data-agy-transport'), 'stream-json')

  const reason = 'Antigravity CLI 1.5.29 is below 1.5.30 (latched on stream-json after 3 failed ACP starts)'
  await view.render(renderDesk({ agy_transport: 'stream-json', agy_transport_fallback_reason: reason }))
  const fbBadge = view.el.querySelector<HTMLElement>('.cc-head-meta .badge.agy-transport.fallback')
  assert.ok(fbBadge, 'fallback badge appears when fallback reason is set')
  assert.equal(fbBadge!.textContent, 'stream-json · fallback')
  assert.equal(fbBadge!.getAttribute('data-agy-transport-fallback'), '1')
  assert.match(fbBadge!.title, /1\.5\.29/)
  assert.equal(fbBadge!.getAttribute('aria-label'), fbBadge!.title)

  // Still surfaces fallback reason even while parked/idle (agy_transport: null).
  await view.render(renderDesk({ proc_live: false, agy_transport: null, agy_transport_fallback_reason: reason }))
  const idleFb = view.el.querySelector<HTMLElement>('.cc-head-meta .badge.agy-transport.fallback')
  assert.ok(idleFb, 'fallback badge stays visible while idle until setting toggled')
})
