// hireatlimit.test.tsx: end-to-end UI regression tests for hiring when every
// signed-in account is at its usage limit (user rulings 2026-12-08).
//
// Run:  cd apps/desktop/renderer && node tests/run.mjs hireatlimit

import { FakeServer, flush, inAct, installFetch, mountView } from './harness'
import test from 'node:test'
import assert from 'node:assert/strict'
import { DraftNode, SpawnChips, UserNode } from '../src/canvas/cards'
import { HireSheet } from '../src/canvas/OrgCanvas'
import { agentMenuEntries, projectMenuEntries } from '../src/canvas/agentmenu'
import { DraftScopeModal } from '../src/canvas/modals'
import { hireAccount } from '../src/canvas/hireaccount'
import { quickChatChoices } from '../src/quickchat-availability'
import { QuickChat } from '../src/QuickChatBox'
import { quickStaffEntry, type QuickStaffPreview } from '../src/canvas/quickstaff'
import { DeskModelButton } from '../src/canvas/deskmodel'
import { TemplatePicker } from '../src/shell/templatepicker'
import { prefetchStaffingOptions, resetStaffingOptionsForTests, type StaffingOptions } from '../src/canvas/staffingoptions'
import { syncProviderRegistries, type CanvasNode, type HireState } from '../src/canvas/shared'
import { fmtWhen, setDisplayZone } from '../src/timefmt'
import { legacyAppBackend } from './appfeed-fixture'
import type { TemplatePlan } from '../src/api'
import type { MenuItem } from '../src/canvas/contextmenu'
import type { OpRequest, TreePayload } from '../src/types'

const noop = () => {}
const RESET_ISO = '2026-12-10T07:46:18Z'
const WARN = { account: 'openai-1', window: '7 d', percent: 100, resets_at: RESET_ISO, source: 'usage' }
const AGY_WARN = { account: 'google/primary', window: 'Gemini Models · Five Hour', percent: 100, resets_at: RESET_ISO, source: 'usage' }

const codexOn: HireState = { enabled: true, installed: true, reason: null, userEnabled: true, offeredTiers: ['sol', 'luna', 'terra', 'astra'] }
const claudeOut: HireState = { enabled: false, installed: true, signedOut: true, reason: 'Run `claude` to sign in.', userEnabled: true }

function galaxyPayload(): Record<string, unknown> {
  return {
    tiers: [{
      tier: 'sol', provider: 'openai', seat: 2, efforts: ['low', 'medium', 'high'],
      default_ok: false, native_ok: false, by_room: ['openai-1'],
      accounts: [{
        value: 'openai-1', id: 'openai-1', provider: 'openai', ambient: false,
        email: 'owner-secret@example.com', kind: 'subscription', limit_warning: WARN,
      }],
      limit_warnings: [WARN],
    }],
    spent: [],
    limit_warnings: { sol: [WARN] },
    at: 1, stale: false, errors: [], loading: false, generation: 1,
  }
}

async function seedGalaxy(t: { after: (fn: () => void) => void }, org = 'galaxy', payload = galaxyPayload()) {
  const old = globalThis.fetch
  setDisplayZone('Asia/Jerusalem')
  resetStaffingOptionsForTests()
  globalThis.fetch = legacyAppBackend((async (input: RequestInfo | URL) => {
    const path = new URL(String(input), 'http://localhost').pathname
    if (path.endsWith('/staffing-options')) {
      return new Response(JSON.stringify(payload), { headers: { 'Content-Type': 'application/json' } })
    }
    if (path === '/api/providers') {
      return new Response(JSON.stringify({
        providers: [
          { id: 'openai', label: 'Codex', cli: 'codex', hire_enabled: true, user_enabled: true, status: { installed: true, connected: true }, tiers: [] },
          { id: 'claude', label: 'Claude', cli: 'claude', hire_enabled: false, hire_reason: 'signed_out', reason: 'Run `claude` to sign in.', user_enabled: true, status: { installed: true, connected: false }, tiers: [] },
        ],
        checking: false,
      }), { headers: { 'Content-Type': 'application/json' } })
    }
    if (path.startsWith('/api/accounts')) {
      return new Response(JSON.stringify({
        accounts: [{
          id: 'openai-1', provider: 'openai', label: 'Work', email: 'owner-secret@example.com',
          auth: 'authenticated', enabled: true, ambient: false, mode: 'subscription',
        }],
        host_identity: {},
      }), { headers: { 'Content-Type': 'application/json' } })
    }
    if (path === '/api/charters') {
      return new Response(JSON.stringify({ charters: [] }), { headers: { 'Content-Type': 'application/json' } })
    }
    if (path === '/api/mcp') {
      return new Response(JSON.stringify({ servers: [], details: [] }), { headers: { 'Content-Type': 'application/json' } })
    }
    return new Response(JSON.stringify({}), { headers: { 'Content-Type': 'application/json' } })
  }) as typeof fetch)
  t.after(() => { globalThis.fetch = old; resetStaffingOptionsForTests(); setDisplayZone(null); localStorage.clear() })
  await prefetchStaffingOptions(org)
}

test('SpawnChips keeps at-limit tiers clickable with warning, clear cost badge wording, local reset, and no email', async (t) => {
  await seedGalaxy(t)
  const spawned: string[] = []
  const view = await mountView(
    <SpawnChips seats={{ sol: 2, opus: 4 }} codexHire={codexOn} claudeHire={claudeOut}
      onSpawn={(tier) => spawned.push(tier)} />,
    (el) => el,
  )
  t.after(() => view.unmount())
  const sol = view.el.querySelector<HTMLButtonElement>('button.t-sol')!
  assert.ok(sol, 'sol chip must render')
  assert.equal(sol.disabled, false, 'at-limit sol chip must stay clickable')
  assert.equal(sol.classList.contains('limit-warn'), true, 'at-limit sol chip must wear .limit-warn')
  assert.match(sol.title, /\(2 credits\)/, `cost badge must read "(2 credits)", got: ${sol.title}`)
  assert.doesNotMatch(sol.title, /\(-2\)/, `must not tack (-2) after warning, got: ${sol.title}`)
  assert.match(sol.title, /openai-1/)
  assert.match(sol.title, /7 d/)
  assert.match(sol.title, /100%/)
  assert.ok(sol.title.includes(fmtWhen(RESET_ISO)), `expected local reset ${fmtWhen(RESET_ISO)} in: ${sol.title}`)
  assert.ok(!sol.title.includes(RESET_ISO), `must not render raw UTC ISO timestamp: ${sol.title}`)
  assert.ok(!sol.title.includes('owner-secret@example.com'), `must never leak email in warning: ${sol.title}`)
  await inAct(() => { sol.click() })
  assert.deepEqual(spawned, ['sol'])

  // Signed-out Claude chip stays disabled with clear "(4 credits)" next to the tier name.
  const opus = view.el.querySelector<HTMLButtonElement>('button.t-opus')!
  assert.equal(opus.disabled, true)
  assert.match(opus.title, /^opus \(4 credits\) — Claude;/, `disabled chip wording: ${opus.title}`)
  assert.doesNotMatch(opus.title, /\(-4\)/)
})

test('HireSheet keeps at-limit tiers selectable and shows an inline limit warning banner', async (t) => {
  await seedGalaxy(t)
  const hired: string[] = []
  const anchor = { id: 'boss', tier: 'sol', state: 'live', children: [] } as unknown as CanvasNode
  const view = await mountView(
    <HireSheet anchor={anchor} seats={{ sol: 2 }} codexHire={codexOn} claudeHire={claudeOut}
      defaultGrant={0} onHire={(tier) => hired.push(tier)} onClose={noop} />,
    (el) => el,
  )
  t.after(() => view.unmount())
  const sol = document.querySelector<HTMLButtonElement>('.hs-tiers button.t-sol')!
  assert.ok(sol)
  assert.equal(sol.disabled, false)
  assert.equal(sol.classList.contains('limit-warn'), true)
  await inAct(() => { sol.click() })
  const banner = document.querySelector('.hire-limit-warn')
  assert.ok(banner, 'HireSheet must show an inline .hire-limit-warn banner for an at-limit tier')
  assert.match(banner!.textContent ?? '', /openai-1/)
  assert.match(banner!.textContent ?? '', /7 d/)
  assert.match(banner!.textContent ?? '', /100%/)
  assert.ok((banner!.textContent ?? '').includes(fmtWhen(RESET_ISO)))
})

test('agent, project, and switchboard context menus keep at-limit tiers enabled with warning tint and tooltip', async (t) => {
  await seedGalaxy(t)
  const agent = { id: 'boss', state: 'live', tier: 'sol', children: [], scope: { tools: {}, add_dirs: [] } } as unknown as CanvasNode
  const project = { ...agent, id: 'proj', kind: 'project', tier: 'project' } as unknown as CanvasNode

  for (const [label, entries] of [
    ['agent', agentMenuEntries(agent, { onInbox: noop, onSettings: noop, onHire: noop }, { codexHire: codexOn })],
    ['project', projectMenuEntries(project, { onInbox: noop, onSettings: noop, onHire: noop }, { codexHire: codexOn })],
  ] as const) {
    const hire = entries.find((e) => e !== 'sep' && 'label' in e && /Hire/.test(e.label)) as MenuItem
    const sol = (hire.children as MenuItem[]).find((c) => c.label === 'sol')!
    assert.ok(sol, `${label} menu must list sol`)
    assert.equal(sol.disabled, false, `${label}: sol must stay enabled`)
    assert.equal(sol.warning, true, `${label}: sol must carry warning flag`)
    assert.match(sol.title ?? '', /openai-1/)
    assert.match(sol.title ?? '', /7 d/)
    assert.ok((sol.title ?? '').includes(fmtWhen(RESET_ISO)))
  }

  // UserNode switchboard context menu
  const view = await mountView(
    <UserNode pos={{ x: 0, y: 0 }} isDrop={false} stats={{ circ: 0, seats: 0, free: 0 }} pip={null}
      seats={{ sol: 2 }} codexHire={codexOn} pxc={1} zoom={1} slug="galaxy" toast={noop}
      map={new Map()} op={async () => ({})} onSpawn={noop} onMailLink={noop} onWorkLink={noop}
      focused={false} eyeW={600} posX={() => 0} />,
    (el) => el,
  )
  t.after(() => view.unmount())
  await inAct(() => {
    view.el.querySelector('.sq')!.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, button: 2 }))
  })
  await flush(2)
  const hireRoot = [...document.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')].find((b) => b.textContent?.includes('Hire an agent'))!
  await inAct(() => { hireRoot.parentElement!.dispatchEvent(new MouseEvent('mouseover', { bubbles: true })) })
  await flush(2)
  const solItem = [...document.querySelectorAll<HTMLButtonElement>('.ctxmenu-submenu [role="menuitem"]')].find((b) => b.textContent === 'sol')!
  assert.ok(solItem)
  assert.equal(solItem.disabled, false)
  assert.match(solItem.title, /openai-1/)
  assert.ok(solItem.title.includes(fmtWhen(RESET_ISO)))
})

test('DraftNode and DraftScopeModal keep limited signed-in account selectable and display inline warning', async (t) => {
  await seedGalaxy(t)
  const tree = { slug: 'galaxy', name: 'Galaxy', roots: [], tiers: { sol: 2 }, default_top_grant: 50, dirs: [] } as unknown as TreePayload
  const draft = { parent: null, tier: 'sol' }
  const view = await mountView(
    <DraftNode pos={{ x: 0, y: 0 }} draft={draft} map={new Map()} seats={{ sol: 2 }}
      maxTop={1000} defaultTop={50} tree={tree} zoom={1} pxc={1}
      hires={{ codexHire: codexOn }} onConfirm={noop} onCancel={noop} />,
    (el) => el,
  )
  t.after(() => view.unmount())
  await flush(4)
  const cardWarn = view.el.querySelector('.df-limit-warn')
  assert.ok(cardWarn, 'DraftNode must display inline .df-limit-warn when effective account is at limit')
  assert.match(cardWarn!.textContent ?? '', /openai-1/)
  assert.match(cardWarn!.textContent ?? '', /7 d/)
  assert.ok((cardWarn!.textContent ?? '').includes(fmtWhen(RESET_ISO)))

  const modal = await mountView(
    <DraftScopeModal draft={draft} map={new Map()} tree={tree} scope={null} tab="model"
      hires={{ codexHire: codexOn }}
      accounts={[{ id: 'openai-1', provider: 'openai', label: 'Work', email: 'owner-secret@example.com', auth: 'authenticated', enabled: true }]}
      onSave={noop} close={noop} />,
    (el) => el,
  )
  t.after(() => modal.unmount())
  await flush(4)
  const acctSelect = document.querySelector<HTMLSelectElement>('select[aria-label="Account"]')!
  assert.ok(acctSelect)
  assert.equal(acctSelect.value, 'openai-1', 'limited signed-in account must stay pre-selected and selectable')
  const modalWarn = document.querySelector('.hire-limit-warn')
  assert.ok(modalWarn, 'DraftScopeModal must render .hire-limit-warn under Account')
  assert.match(modalWarn!.textContent ?? '', /openai-1/)
  assert.ok((modalWarn!.textContent ?? '').includes(fmtWhen(RESET_ISO)))
})

test('hireAccount prefers an account with room over a limited org default, and soonest reset when all are limited', async (t) => {
  await seedGalaxy(t, 'room-org', {
    tiers: [{
      tier: 'sol', provider: 'openai', seat: 2, efforts: ['high'],
      default_ok: false, native_ok: false, by_room: ['openai-2', 'openai-1'],
      accounts: [
        { value: 'openai-2', id: 'openai-2', provider: 'openai', ambient: false, kind: 'subscription' },
        { value: 'openai-1', id: 'openai-1', provider: 'openai', ambient: false, kind: 'subscription', limit_warning: WARN },
      ],
    }],
    spent: [], at: 1, stale: false, errors: [], loading: false, generation: 1,
  })
  assert.equal(hireAccount('room-org', 'sol', 'openai-1'), 'openai-2',
    'account with room must beat a limited org default')

  await seedGalaxy(t, 'all-lim-org', {
    tiers: [{
      tier: 'sol', provider: 'openai', seat: 2, efforts: ['high'],
      default_ok: false, native_ok: false, by_room: ['openai-2', 'openai-1'],
      accounts: [
        { value: 'openai-2', id: 'openai-2', provider: 'openai', ambient: false, kind: 'subscription',
          limit_warning: { account: 'openai-2', window: '7 d', percent: 100, resets_at: '2026-12-09T07:46:18Z', source: 'usage' } },
        { value: 'openai-1', id: 'openai-1', provider: 'openai', ambient: false, kind: 'subscription', limit_warning: WARN },
      ],
      limit_warnings: [WARN],
    }],
    spent: [], at: 1, stale: false, errors: [], loading: false, generation: 1,
  })
  assert.equal(hireAccount('all-lim-org', 'sol', null), 'openai-2',
    'when all signed-in accounts are at limit, pick soonest reset')
})

test('QuickChat keeps all-limited signed-in tiers (registered and native) hireable with warning', async (t) => {
  await seedGalaxy(t)
  const tree = { slug: 'galaxy', name: 'Galaxy', roots: [], default_top_grant: 50 } as unknown as TreePayload
  const nativeOnlyOpts = {
    tiers: [{
      tier: 'hydrogen', provider: 'google', seat: 1, efforts: ['high'],
      default_ok: true, native_ok: false, by_room: ['google/primary'], accounts: [],
      native_limit_warning: AGY_WARN, limit_warnings: [AGY_WARN],
    }],
    spent: [], at: 1, stale: false, errors: [], loading: false, generation: 1,
  } as unknown as StaffingOptions
  const nativeChoices = quickChatChoices(nativeOnlyOpts, tree, new Map(), null)
  assert.equal(nativeChoices.length, 1, 'exhausted signed-in native Antigravity must remain a QuickChat choice')
  assert.equal((nativeChoices[0] as { limitWarning?: { account: string } }).limitWarning?.account, 'google/primary')

  const ops: OpRequest[] = []
  const view = await mountView(
    <QuickChat slug="galaxy" tree={tree} op={async (body) => { ops.push(body); return { node: body.name } }}
      toast={noop} onHired={noop} />,
    (el) => el,
  )
  t.after(() => view.unmount())
  await inAct(async () => { await flush(12) })
  const modelBtn = view.el.querySelector<HTMLButtonElement>('.quickchat-model')!
  assert.ok(modelBtn.querySelector('.tier.t-sol'), 'QuickChat must offer sol instead of "no model"')
  assert.equal(modelBtn.classList.contains('limit-warn'), true, 'QuickChat model button must wear .limit-warn')
  assert.match(modelBtn.title, /openai-1/)
  assert.ok(modelBtn.title.includes(fmtWhen(RESET_ISO)))

  const input = view.el.querySelector<HTMLInputElement>('.quickchat-input')!
  await inAct(async () => {
    const set = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value')!.set!
    set.call(input, 'triage galaxy')
    input.dispatchEvent(new window.Event('input', { bubbles: true }))
    await flush(2)
    input.dispatchEvent(new window.KeyboardEvent('keydown', { key: 'Enter', bubbles: true }))
    await flush(8)
  })
  assert.equal(ops.length, 1)
  assert.equal(ops[0]!.tier, 'sol')
  assert.equal(ops[0]!.account, 'openai-1')
})

test('quickStaffEntry keeps at-limit tiers and accounts selectable with warning flag and tooltip', async (t) => {
  await seedGalaxy(t)
  const preview = {
    mode: 'top_level', configured_mode: 'top_level',
    owner: { node: 'boss', born: '1' }, fallback: false,
    disclosure: 'Staff immediately at top level. Choose a model.',
    models: [{
      tier: 'sol', seat: 2, efforts: ['high'], default_ok: false,
      accounts: [{
        value: 'openai-1', id: 'openai-1', provider: 'openai', ambient: false,
        email: null, kind: 'subscription', limit_warning: WARN,
      }],
      limit_warnings: [WARN],
    }],
  } as unknown as QuickStaffPreview
  const entry = quickStaffEntry('galaxy', 'ticket-1', preview, noop)
  const sol = entry.children![0] as MenuItem
  assert.equal(sol.disabled, undefined)
  assert.equal(sol.warning, true, 'at-limit Quick Staff model row must carry warning')
  assert.match(sol.title ?? '', /openai-1/)
  assert.ok((sol.title ?? '').includes(fmtWhen(RESET_ISO)))
  const acct = ((sol.children![0] as MenuItem).children![0] as MenuItem)
  assert.equal(acct.warning, true, 'at-limit Quick Staff account row must carry warning')
  assert.match(acct.title ?? '', /openai-1/)
})

test('DeskModelButton (out-of-scope switch_model) still excludes accounts carrying limit_warning', async (t) => {
  installFetch(new FakeServer())
  localStorage.clear()
  resetStaffingOptionsForTests()
  const oldFetch = globalThis.fetch
  globalThis.fetch = legacyAppBackend((async (input: RequestInfo | URL) => {
    const path = new URL(String(input), 'http://localhost').pathname
    if (path === '/api/providers') {
      return new Response(JSON.stringify({ providers: [{ id: 'openai', hire_enabled: true, status: { installed: true } }] }), { headers: { 'Content-Type': 'application/json' } })
    }
    if (path.endsWith('/staffing-options')) {
      return new Response(JSON.stringify({
        tiers: [
          { tier: 'sol', seat: 2, efforts: ['high'], default_ok: true, native_ok: false, accounts: [{ value: 'openai-1', id: 'openai-1', provider: 'openai', ambient: false, limit_warning: WARN }] },
          { tier: 'luna', seat: 1, efforts: ['high'], default_ok: false, native_ok: false, accounts: [{ value: 'openai-1', id: 'openai-1', provider: 'openai', ambient: false, limit_warning: WARN }] },
        ],
        spent: [], errors: [], loading: false,
      }), { headers: { 'Content-Type': 'application/json' } })
    }
    return new Response(JSON.stringify({}), { headers: { 'Content-Type': 'application/json' } })
  }) as typeof fetch)
  t.after(() => { globalThis.fetch = oldFetch; resetStaffingOptionsForTests(); localStorage.clear() })
  syncProviderRegistries({ providers: [{ id: 'openai', tiers: [{ tier: 'sol' }, { tier: 'luna' }] }] })
  const worker = { id: 'worker', tier: 'sol', state: 'live', generation: 1, children: [], seat: 2, grant: 0, free: 0, scope: { tools: {}, add_dirs: [] } } as unknown as CanvasNode
  const view = await mountView(<DeskModelButton node={worker} slug="strict" op={async () => ({})} toast={noop} />, (el) => el)
  t.after(() => view.unmount())
  await inAct(async () => { await flush(16) })
  await inAct(async () => {
    view.el.querySelector<HTMLButtonElement>('[aria-label="Change model for worker"]')!.click()
    await flush(12)
  })
  assert.equal(!!document.querySelector('[aria-label="Change agent model"] .t-luna'), false,
    'switch_model picker must continue excluding accounts with limit_warning')
})

test('TemplatePicker displays localized limit_warning on at-limit planned slots without raw UTC or emails', async (t) => {
  setDisplayZone('Asia/Jerusalem')
  const oldFetch = globalThis.fetch
  const plan = {
    id: 'devteam-codex', name: 'Dev team (Codex)', ok: true, blocked: [], top_grant: 10, org_md: false,
    offered: [{ tier: 'sol', seat: 2, provider: 'openai' }],
    agents: [{
      slot: 'lead', name: 'lead', parent: null, depth: 0, tier: 'sol', requested_tier: 'sol',
      note: null, account: 'openai-1', provider: 'openai', seat: 2, grant: 10, charter: 'none',
      team_charter: null, kickoff: false, blocked: false, dirs_dropped: [],
      limit_warning: WARN,
    }],
  } as unknown as TemplatePlan
  globalThis.fetch = (async (input: RequestInfo | URL) => {
    const path = new URL(String(input), 'http://localhost').pathname
    const body = path.endsWith('/resolve')
      ? plan
      : { templates: [{ id: 'devteam-codex', name: 'Dev team (Codex)', source: 'bundled', path: '/t.json', agents: [{ name: 'lead', tier: 'sol', depth: 0, parent: null }], problems: [] }], dir: '/tpl', loading: false }
    return new Response(JSON.stringify(body), { headers: { 'Content-Type': 'application/json' } })
  }) as typeof fetch
  t.after(() => { globalThis.fetch = oldFetch; setDisplayZone(null) })

  const view = await mountView(
    <TemplatePicker
      choice={{ id: 'devteam-codex', overrides: {}, removed: [], kickoff: false }}
      onChange={noop}
      plan={plan}
      onPlan={noop}
      orgName="galaxy"
      dirs={[]}
    />,
    (el) => el,
  )
  t.after(() => view.unmount())
  await inAct(async () => { await flush(6) })

  const warn = view.el.querySelector('.tp-preview .hire-limit-warn')
  assert.ok(warn, 'TemplatePicker must render inline .hire-limit-warn for a planned slot carrying limit_warning')
  const text = warn!.textContent ?? ''
  assert.match(text, /openai-1/, `warning names account id: ${text}`)
  assert.match(text, /7 d/, `warning names window: ${text}`)
  assert.match(text, /100%/, `warning names percent: ${text}`)
  assert.ok(text.includes(fmtWhen(RESET_ISO)), `warning formats reset in user-local timezone: ${text}`)
  assert.equal(text.includes(RESET_ISO), false, `warning must never show raw UTC ISO: ${text}`)
})
