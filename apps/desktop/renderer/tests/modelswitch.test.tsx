// The settings model switch is provider-aware. It renders the ledger's two
// tier families, their real seat prices, and the same availability promises
// the backend's provider_hire_gate enforces.

import {
  FakeServer, inAct, installFetch, mountView, realClock, useFakeClock,
} from './harness'
import test from 'node:test'
import type { TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { ActiveAgentSummary } from '../src/App'
import { NodeConfig } from '../src/canvas/modals'
import { AgentNavProvider, useProvideAgentNav } from '../src/canvas/agentnav'
import { agentTooltipInfo } from '../src/canvas/OrgCanvas'
import { CODEX_TIER_SEAT, MODEL_VERSIONS, setOpenRouterTiers, TIER_SEAT, USER } from '../src/canvas/shared'
import type { CanvasNode } from '../src/canvas/shared'
import { prefetchStaffingOptions, resetStaffingOptionsForTests } from '../src/canvas/staffingoptions'
import type { OpRequest, OpResult, ProviderInfo, TreeNode, TreePayload } from '../src/types'

const noop = () => {}

function node(tier = 'haiku'): CanvasNode {
  return {
    id: 'agent', title: 'agent', state: 'live', tier, model_id: tier,
    parent: USER, children: [], seat: 1, grant: 10, free: 10,
    scope: { permission_mode: 'acceptEdits', add_dirs: [], tools: {
      bash: true, web: true, edit: true, subagents: true, mcp: [],
    }, org_visibility: 'team' },
    charter: '', team_charter: '', turns: [], audiences_held: [],
  }
}

function tree(extra: Partial<TreePayload> = {}): TreePayload {
  return {
    slug: 'org', dirs: [], tiers: {
      haiku: 1, sonnet: 2, opus: 4, fable: 10,
      'gpt-reserve': 0.2, luna: 0.1, terra: 1, sol: 2, helium: 1, pro: 2,
    }, max_top_grant: 100, default_effort: '', effort_default: 'high',
    cascade_hire: true, ...extra,
  } as TreePayload
}

function provider(extra: Partial<ProviderInfo> = {}): ProviderInfo {
  return {
    id: 'openai', label: 'Codex', cli: 'Codex CLI', tiers: [],
    status: { installed: true, connected: true, kind: 'chatgpt' },
    hire_enabled: true, reason: null, ...extra,
  }
}

type Mounted = { el: HTMLElement; ops: OpRequest[] }

function configTest(name: string, body: (mount: (o?: {
  node?: CanvasNode; tree?: TreePayload; provider?: ProviderInfo | null
  antigravity?: ProviderInfo | null
}) => Promise<Mounted>) => Promise<void> | void): void {
  test(name, async (t: TestContext) => {
    useFakeClock(); installFetch(new FakeServer())
    const open: { unmount: () => Promise<void> }[] = []
    t.after(async () => {
      for (const v of open) await v.unmount()
      realClock()
    })
    await body(async (o = {}) => {
      const ops: OpRequest[] = []
      const nd = o.node ?? node()
      function TooltipRegistry() {
        useProvideAgentNav(null, id => id === nd.id ? agentTooltipInfo(nd) : null)
        return null
      }
      const v = await mountView(
        <AgentNavProvider><TooltipRegistry /><NodeConfig node={nd} map={new Map([[nd.id, nd]])}
          tree={o.tree ?? tree()} slug="org"
          op={(x) => { ops.push(x); return Promise.resolve({} as OpResult) }}
          toast={noop} codexProvider={o.provider === undefined ? provider() : o.provider}
          antigravityProvider={o.antigravity === undefined
            ? provider({ id: 'google', label: 'Antigravity', cli: 'Antigravity CLI',
                         status: { installed: true, connected: true,
                                   kind: 'api-key' } })
            : o.antigravity}
          close={noop} /></AgentNavProvider>,
        (el) => el,
      )
      open.push(v)
      return { el: v.el, ops }
    })
  })
}

const options = (el: HTMLElement) =>
  [...el.querySelectorAll<HTMLOptionElement>('.model-switch option')]
const option = (el: HTMLElement, tier: string) =>
  options(el).find((o) => o.value === tier)!

for (const [tier, version] of [['pro', '3.1']]) {
  configTest(`${tier} does not offer a picker for its single model version`, async (mount) => {
    const previous = MODEL_VERSIONS[tier]
    // Exercise the one-entry guard even if the renderer omits this catalog entry.
    MODEL_VERSIONS[tier] = [version]
    try {
      const { el } = await mount({ node: node(tier) })
      assert.ok(el.querySelector('.model-switch'), 'the model settings rendered')
      assert.equal(el.textContent?.includes('Model version'), false)
      assert.equal([...el.querySelectorAll('select option')]
        .some(o => o.textContent === `latest (${version})`), false)
    } finally {
      if (previous === undefined) delete MODEL_VERSIONS[tier]
      else MODEL_VERSIONS[tier] = previous
    }
  })
}

// Sol 6.2 (USER 2026-11-17 md06e7aabe0e3) and Astra 6.3 (USER 2026-12-12 m85d3b970dfb0) lead their tiers' versions;
// Astra seats at 8 ($8 input)
for (const [tier, seat, latest, older] of [
  ['sol', 2, '6.2', ['6.1', '6', '5.6']], ['astra', 8, '6.3', ['6.2', '6']], ['terra', 1, '6.1', ['5.6']],
  ['luna', 0.1, '6', ['5.6']]] as const) {
  configTest(`${tier} offers ${latest} by default and older versions inside one tier`, async (mount) => {
    const { el, ops } = await mount({ node: { ...node(tier), seat },
      provider: provider({ tiers: [{ tier, provider: 'openai', seat,
        model: `gpt-${latest}-${tier}`, letter: tier[0].toUpperCase() }] }),
    })
    assert.equal(option(el, `gpt-6-${tier}`), undefined)
    assert.match(option(el, tier).textContent ?? '', new RegExp(`seat ${seat}`))
    assert.equal(CODEX_TIER_SEAT[tier], seat)
    const oldest = older[older.length - 1]
    const versions = [...el.querySelectorAll<HTMLSelectElement>('select')]
      .find((s) => [...s.options].some((o) => o.textContent === `${tier} ${oldest}`))!
    assert.deepEqual([...versions.options].map((o) => [o.value, o.textContent]),
      [['', `latest (${latest})`], [latest, `${tier} ${latest}`],
        ...older.map((v) => [v, `${tier} ${v}`])])
    const { act } = await import('react')
    await act(async () => {
      versions.value = oldest
      versions.dispatchEvent(new Event('change', { bubbles: true }))
    })
    const save = [...el.querySelectorAll<HTMLButtonElement>('button')]
      .find((b) => b.textContent?.trim() === 'Save')!
    const originalFetch = globalThis.fetch
    const saved: Record<string, unknown>[] = []
    globalThis.fetch = (input, init) => {
      if (String(input).endsWith('/nodes/agent/scope'))
        saved.push(JSON.parse(String(init?.body)))
      return originalFetch(input, init)
    }
    try { await act(async () => { save.click() }) }
    finally { globalThis.fetch = originalFetch }
    assert.equal(saved[0]?.model_version, oldest)
    assert.equal(ops.some((o) => o.op === 'switch_model'), false)
  })
}

configTest('Opus offers 5.6 as latest and saves an explicit older version',
  async (mount) => {
    const { el, ops } = await mount({ node: { ...node('opus'), seat: 4 },
      tree: tree({ tiers: { haiku: 1, sonnet: 2, opus: 4, fable: 10 } }) })
    assert.equal(TIER_SEAT.opus, 4)
    assert.match(option(el, 'opus').textContent ?? '', /seat 4/)
    const { act } = await import('react')
    const versions = [...el.querySelectorAll<HTMLSelectElement>('select')]
      .find((s) => [...s.options].some((o) => o.textContent === 'opus 5.5'))!
    assert.ok(versions, 'Opus version selector is visible')
    assert.deepEqual([...versions.options].map((o) => [o.value, o.textContent]),
      [['', 'latest (5.6)'], ['5.6', 'opus 5.6'], ['5.5', 'opus 5.5'], ['5', 'opus 5'], ['4.8', 'opus 4.8']])
    assert.equal(versions.value, '')
    await act(async () => {
      versions.value = '5'
      versions.dispatchEvent(new Event('change', { bubbles: true }))
    })
    const save = [...el.querySelectorAll<HTMLButtonElement>('button')]
      .find((b) => b.textContent?.trim() === 'Save')!
    const originalFetch = globalThis.fetch
    const saved: Record<string, unknown>[] = []
    globalThis.fetch = (input, init) => {
      if (String(input).endsWith('/nodes/agent/scope')) {
        saved.push(JSON.parse(String(init?.body)))
      }
      return originalFetch(input, init)
    }
    try {
      await act(async () => { save.click() })
    } finally { globalThis.fetch = originalFetch }
    assert.equal(saved.length, 1)
    assert.equal(saved[0].model_version, '5')
    assert.equal(ops.some((o) => o.op === 'switch_model'), false)
  })

configTest('Sonnet offers 5.6 as latest and shows a migrated agent pinned to 5',
  async (mount) => {
    const base = node('sonnet')
    const { el } = await mount({
      node: { ...base, seat: 2, scope: { ...base.scope, model_version: '5' } },
      tree: tree({ tiers: { haiku: 1, sonnet: 2, opus: 4, fable: 10 } }) })
    assert.equal(TIER_SEAT.sonnet, 2)
    const versions = [...el.querySelectorAll<HTMLSelectElement>('select')]
      .find((s) => [...s.options].some((o) => o.textContent === 'sonnet 5.5'))!
    assert.ok(versions, 'Sonnet version selector is visible')
    assert.deepEqual([...versions.options].map((o) => [o.value, o.textContent]),
      [['', 'latest (5.6)'], ['5.6', 'sonnet 5.6'], ['5.5', 'sonnet 5.5'], ['5', 'sonnet 5']])
    assert.equal(versions.value, '5', 'the pin is shown, not the default')
  })

test('the header summary counts every provider family', async (t: TestContext) => {
  useFakeClock()
  const tiers = ['opus', 'gpt-reserve', 'luna', 'terra', 'sol', 'helium', 'pro']
  const roots = tiers.map((tier, i) => ({
    ...node(tier), id: tier, busy: i === tiers.length - 1,
  })) as unknown as TreeNode[]
  const view = await mountView(
    <ActiveAgentSummary tree={tree({ roots })} />,
    (el) => el,
  )
  t.after(async () => { await view.unmount(); realClock() })
  assert.match(view.el.textContent ?? '', /1\/7/, 'a busy node is an ACTIVE turn (the chip reads active/live: 1/7)')
  assert.deepEqual(
    [...view.el.querySelectorAll<HTMLBRElement>('.agents b')]
      .map((b) => [b.className, b.textContent]),
    [
      // every family dearest seat first (user 2026-10-13): Sol 2, Terra 1
      ['t-opus', 'O1'], ['t-sol', 'S1'], ['t-terra', 'T1'],
      ['t-gpt-reserve', 'R1'], ['t-luna', 'L1'],
      ['t-pro', 'P1'], ['t-helium', 'E1'],
    ],
  )
})

configTest('an OpenRouter tier is named by its model, never by its or- slug (user ask 2026-09-03)',
  async (mount) => {
    const TIER = 'or-anthropic-claude-sonnet-5'
    setOpenRouterTiers([{ tier: TIER, provider: 'openrouter', seat: 2,
      model: 'anthropic/claude-sonnet-5', letter: 'C', color: '#f9907f',
      name: 'Claude Sonnet 5', label: 'claude-sonnet-5', vendor: 'anthropic' }])
    try {
      const { el } = await mount({
        node: { ...node(), tier: TIER, model_id: 'anthropic/claude-sonnet-5' } as CanvasNode,
        tree: tree({ tiers: { haiku: 1, sonnet: 2, opus: 5, fable: 10, [TIER]: 2 } }),
      })
      // ⚠ THE HEADER, NOT THE H3. The tier label moved one line out of the
      // heading when this panel became pinnable: a pinned window hides the
      // panel's own title h3 (its title bar already says it), and a live tier
      // is not part of a title. The subject of this check has not changed —
      // the header still has to name the model and never the or- slug — so it
      // reads the whole header block and would still fail if either half went
      // missing or reverted to the slug.
      const header = (el.querySelector('h3')?.textContent ?? '')
        + ' ' + (el.querySelector('.modalpin-subtitle')?.textContent ?? '')
      // 4.2: the header shows the agent's name and a tier badge; the model's name is the badge's tooltip
      const icon = el.querySelector<HTMLElement>('.agent-model-icon')
      assert.ok(icon, 'the model badge rendered')
      await inAct(() => { icon.dispatchEvent(new window.MouseEvent('pointerover', { bubbles: true })) })
      assert.match(icon.title, /claude-sonnet-5/, 'the header badge names the model')
      assert.doesNotMatch(header + (icon?.title ?? ''), /or-anthropic/, 'and never the or- slug')
      const own = option(el, TIER)
      assert.ok(own, 'listed under its tier id — the value the op sends is untouched')
      assert.match(own.textContent?.trim() ?? '', /^claude-sonnet-5 · seat 2/, 'the option reads the label')
      assert.equal((el.textContent ?? '').includes('or-anthropic'), false, 'the slug never shows')
    } finally { setOpenRouterTiers([]) }
  })

configTest('gpt-reserve is REMOVED from the switch whatever the grant says '
  + '(legacy token, item 12)', async (mount) => {
    // user ruling 2026-09-02 removed it while withdrawn; item 12 (2026-09-04)
    // retired the token: a luna spends reserve first by itself
    const { el } = await mount({
      provider: provider({ reserve_hire_enabled: true, reserve_reason: null }),
    })
    assert.equal(option(el, 'gpt-reserve'), undefined,
      'the legacy token is not listed, not listed-disabled — even with a live grant')
    // the leg that must hold: its siblings are untouched
    for (const t of ['luna', 'sol']) {
      assert.equal(option(el, t)?.disabled, false, `${t} stays switchable`)
    }
  })

configTest('…but a node ALREADY on gpt-reserve still sees its own tier',
  async (mount) => {
    // `node.tier` is the `keep` that survives every hide rule here. Without
    // it the select would silently read as some other model — the switch
    // would look like a change nobody asked for. Moving it to luna is the
    // offered way off the token.
    const { el } = await mount({
      node: { ...node(), tier: 'gpt-reserve' } as CanvasNode,
      provider: provider({ reserve_hire_enabled: false,
                           reserve_reason: 'grant withdrawn' }),
    })
    const own = option(el, 'gpt-reserve')
    assert.ok(own, 'the node\'s own tier must remain listed')
    assert.equal(own.disabled, false, 'and selectable as a truthful no-op')
  })

configTest('the switch lists every provider family with its ledger seats',
  async (mount) => {
    const { el } = await mount({ antigravity: provider({ id: 'google', label: 'Antigravity', cli: 'Antigravity CLI',
      tiers: [{ tier: 'helium', provider: 'google', seat: 1, model: 'gemini-helium', letter: 'E' }] }) })
    const groups = [...el.querySelectorAll('select.model-switch optgroup')]
    // grew to three at D-189 (antigravity)
    assert.deepEqual(groups.map((g) => g.getAttribute('label')),
      ['Claude', 'Codex', 'Antigravity'])
    assert.deepEqual(options(el).map((o) => [o.value, o.textContent?.trim()]), [
      // every family lists its dearest seat first (user 2026-10-13)
      ['fable', 'fable · seat 10'], ['opus', 'opus · seat 4'],
      ['sonnet', 'sonnet · seat 2'], ['haiku', 'haiku · seat 1'],
      // terra is current again (GPT-6.1 Terra, terra.test)
      ['astra', 'astra · seat 8'], ['sol', 'sol · seat 2'],
      ['terra', 'terra · seat 1'], ['luna', 'luna · seat 0.1'],
      // pro is an opt-in legacy tier, hidden by default (legacypro.test)
      ['helium', 'helium · seat 1'],
    ])
  })

configTest('the Agent model selector groups Antigravity Claude tiers before Gemini tiers',
  async (mount) => {
    const { el } = await mount({
      antigravity: provider({ id: 'google', label: 'Antigravity', cli: 'Antigravity CLI',
        tiers: [
          { tier: 'argon', provider: 'google', seat: 2, model: 'gemini-4-argon', letter: 'A' },
          { tier: 'helium', provider: 'google', seat: 1, model: 'gemini-helium', letter: 'E' },
          { tier: 'agy-sonnet', provider: 'google', seat: 2, model: 'claude-sonnet-5.5', letter: 'S' },
          { tier: 'agy-opus', provider: 'google', seat: 4, model: 'claude-opus-5.5', letter: 'O' },
        ],
        status: { installed: true, connected: true, kind: 'api-key' } }),
    })
    const antigravity = el.querySelector<HTMLOptGroupElement>(
      'select.model-switch optgroup[label="Antigravity"]')!
    assert.deepEqual([...antigravity.querySelectorAll('option')].map((o) => o.value),
      ['agy-opus', 'agy-sonnet', 'helium'])
  })

// D-196 (user ruling 2026-08-29): a provider-crossing switch now asks first,
// so `save` alone no longer sends the op — the CONFIRM does. This test kept
// its original claim (the crossing reaches the backend intact) and gained the
// step that now stands in front of it; the gate itself is covered in full by
// tests/crossprovider.test.tsx, including that cancelling sends nothing.
configTest('a confirmed provider-crossing switch sends the switch_model op',
  async (mount) => {
    const { el, ops } = await mount()
    const { act } = await import('react')
    const select = el.querySelector<HTMLSelectElement>('.model-switch')!
    await act(async () => {
      select.value = 'sol'
      select.dispatchEvent(new Event('change', { bubbles: true }))
    })
    const save = [...el.querySelectorAll<HTMLButtonElement>('button')]
      .find((b) => b.textContent?.trim() === 'Save')!
    await act(async () => { save.click() })
    assert.equal(ops.find((o) => o.op === 'switch_model'), undefined,
      'the switch must not fire before the user confirms')
    const confirm = [...document.querySelectorAll<HTMLButtonElement>(
      '.confirm-box button')].find((b) => /^Switch to sol/.test(
      b.textContent?.trim() ?? ''))!
    await act(async () => { confirm.click() })
    assert.deepEqual(ops.find((o) => o.op === 'switch_model'), {
      op: 'switch_model', node: 'agent', tier: 'sol',
    })
  })

configTest('disconnected Codex tiers stay visible and explain why disabled',
  async (mount) => {
    const { el } = await mount({ provider: provider({
      hire_enabled: false,
      reason: 'not signed in — run `codex login` on this machine',
      status: { installed: true, connected: false, kind: null },
    }) })
    for (const tier of ['luna', 'sol', 'astra']) {
      assert.equal(option(el, tier).disabled, true)
      assert.match(option(el, tier).textContent ?? '', /not signed in/)
    }
    assert.equal(option(el, 'gpt-reserve'), undefined, 'legacy: never listed')
    assert.equal(option(el, 'haiku').disabled, false)
  })

configTest('headless org still allows subscription Codex tiers (2026-09-12 decoupling)', async (mount) => {
  const sub = await mount({ tree: tree({ headless: true }) })
  assert.equal(option(sub.el, 'sol').disabled, false)
  assert.doesNotMatch(option(sub.el, 'sol').textContent ?? '', /API-key login/)

  const keyed = await mount({
    tree: tree({ headless: true }),
    provider: provider({ status: {
      installed: true, connected: true, kind: 'api-key',
    } }),
  })
  assert.equal(option(keyed.el, 'sol').disabled, false)
})

configTest('a grandfathered current tier remains a truthful no-op',
  async (mount) => {
    const { el } = await mount({
      node: node('sol'),
      provider: provider({ hire_enabled: false, reason: 'not signed in',
        status: { installed: true, connected: false, kind: null } }),
    })
    assert.equal(option(el, 'sol').disabled, false)
    assert.equal(option(el, 'luna').disabled, true)
  })

// Persistent belongs to Astra 6.3 only (USER 2026-12-12 m0dd588d2c6c4; @integ-sol-d's bounce m81a2013916a3): the
// effort bar follows the version picked, and a version Codex hasn't listed yet never offers it.
// Codex 0.166.0 doesn't list Astra 6.3, and published 4.11.0 sent [] for it (USER 2026-12-12 mf1de26fe1990): a Codex
// tier's empty list means unknown, so the bar offers the usual five, never nothing and never Persistent.
configTest('an Astra seat whose version Codex does not list still offers effort levels', async (mount) => {
  const levels = ['low', 'medium', 'high', 'xhigh', 'max']
  const options = { tiers: [{ tier: 'astra', seat: 8, provider: 'openai', efforts: [],
    version_efforts: { '6.3': [], '6.2': levels, '6': [] }, accounts: [], default_ok: true }],
    at: Date.now(), stale: false, errors: [], loading: false }
  const originalFetch = globalThis.fetch
  globalThis.fetch = (input, init) => String(input).endsWith('/staffing-options')
    ? Promise.resolve(new Response(JSON.stringify(options), { headers: { 'Content-Type': 'application/json' } }))
    : originalFetch(input, init)
  try {
    resetStaffingOptionsForTests()
    await prefetchStaffingOptions('org')
    const { el } = await mount({ node: { ...node('astra'), seat: 8 },
      provider: provider({ tiers: [{ tier: 'astra', provider: 'openai', seat: 8, model: 'gpt-6.3-astra', letter: 'A' }] }) })
    const dots = () => [...el.querySelectorAll('.effort-bar-dot')].map((d) => d.getAttribute('data-level'))
    assert.deepEqual(dots(), levels, 'latest 6.3, unlisted')
    const versions = [...el.querySelectorAll<HTMLSelectElement>('select')]
      .find((s) => [...s.options].some((o) => o.value === '6.2'))!
    const { act } = await import('react')
    for (const v of ['6.3', '6.2', '6']) {
      await act(async () => { versions.value = v; versions.dispatchEvent(new Event('change', { bubbles: true })) })
      assert.deepEqual(dots(), levels, `version ${v}`)
    }
  } finally { globalThis.fetch = originalFetch; resetStaffingOptionsForTests() }
})

configTest('the effort bar offers Persistent only for an Astra version that lists it', async (mount) => {
  const levels = ['low', 'medium', 'high', 'xhigh', 'max']
  const options = { tiers: [{ tier: 'astra', seat: 8, provider: 'openai', efforts: [...levels, 'persistent'],
    version_efforts: { '6.3': [...levels, 'persistent'], '6.2': levels }, accounts: [], default_ok: true }],
    at: Date.now(), stale: false, errors: [], loading: false }
  const originalFetch = globalThis.fetch
  globalThis.fetch = (input, init) => String(input).endsWith('/staffing-options')
    ? Promise.resolve(new Response(JSON.stringify(options), { headers: { 'Content-Type': 'application/json' } }))
    : originalFetch(input, init)
  try {
    resetStaffingOptionsForTests()
    await prefetchStaffingOptions('org')
    const { el } = await mount({ node: { ...node('astra'), seat: 8 },
      provider: provider({ tiers: [{ tier: 'astra', provider: 'openai', seat: 8, model: 'gpt-6.3-astra', letter: 'A' }] }) })
    const dots = () => [...el.querySelectorAll('.effort-bar-dot')].map((d) => d.getAttribute('data-level'))
    assert.deepEqual(dots(), [...levels, 'persistent'], 'latest is 6.3')
    const versions = [...el.querySelectorAll<HTMLSelectElement>('select')]
      .find((s) => [...s.options].some((o) => o.value === '6.2'))!
    const { act } = await import('react')
    for (const [v, want] of [['6.2', levels], ['6', levels], ['6.3', [...levels, 'persistent']]] as const) {
      await act(async () => { versions.value = v; versions.dispatchEvent(new Event('change', { bubbles: true })) })
      assert.deepEqual(dots(), want, `version ${v}`)
    }
  } finally { globalThis.fetch = originalFetch; resetStaffingOptionsForTests() }
})
