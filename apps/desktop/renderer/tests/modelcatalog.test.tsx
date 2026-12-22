import { FakeServer, flush, inAct, installFetch, mountView } from './harness'
import test from 'node:test'
import type { TestContext } from 'node:test'
import assert from 'node:assert/strict'
import {
  ALL_TIERS, ALL_TIER_SEAT, ANTIGRAVITY_TIERS, antigravityTierOffer,
  availableAutopsyModels, catalogTierCss, CODEX_ALWAYS_TIERS, CODEX_TIERS,
  CONDITIONAL_ANTIGRAVITY_TIERS, CONDITIONAL_CLAUDE_TIERS, hireTierChoices, isOptInLegacy,
  LEGACY_CODEX_TIERS, legacyMark, MODEL_VERSIONS, MUSE_TIERS,
  OPT_IN_LEGACY_TIERS, optInLegacyDisplayNames, optInLegacyHidden, orderAntigravityTiers,
  providerOf, resetCatalogToShipped, setCatalogTiers, setLangServerTiers,
  setOfferedConditionalTiers, setOpenRouterTiers, setShowLegacyModelsOn,
  syncProviderRegistries, TIER_LETTER, tierLabel, TIERS,
} from '../src/canvas/shared'
import type { HireState } from '../src/canvas/shared'
import { SHIPPED_CATALOG } from '../src/canvas/modelcatalog'
import { clearProviderDiscovery } from '../src/api'
import { blankVersionLabel, versionScopePayload } from '../src/canvas/modelversion'
import { isAntigravityClaudeTier } from '../src/canvas/agytransport'
import { AccountsPanel } from '../src/canvas/accounts'
import type {
  CatalogPayload, CatalogTierEntry, ProviderInfo, ProvidersPayload,
} from '../src/types'

const noop = () => {}
const ON: HireState = { enabled: true, installed: true, reason: null }

/** what `Catalog::payload` sends with no file and no live facts */
const shippedPayload = (): CatalogPayload => structuredClone(SHIPPED_CATALOG)

function fresh(t: TestContext) {
  localStorage.clear()
  clearProviderDiscovery()
  setShowLegacyModelsOn(false)
  setOfferedConditionalTiers([])
  setOpenRouterTiers([])
  setLangServerTiers([])
  resetCatalogToShipped()
  t.after(() => {
    resetCatalogToShipped()
    setOpenRouterTiers([])
    setLangServerTiers([])
    setOfferedConditionalTiers([])
    setShowLegacyModelsOn(false)
    clearProviderDiscovery()
    localStorage.clear()
  })
}

/** The tables as they were written by hand before the UI read the engine's list (integ/4.15.0 26664fd). */
const BEFORE = {
  tiers: ['haiku', 'sonnet', 'opus', 'fable', 'mythos'],
  conditionalClaude: ['mythos'],
  codex: ['gpt-reserve', 'luna', 'terra', 'sol', 'astra'],
  codexAlways: ['luna', 'terra', 'sol', 'astra'],
  legacyCodex: ['gpt-reserve'],
  agy: ['flash', 'hydrogen', 'helium', 'pro', 'argon', 'krypton', 'neon', 'carbon', 'titanium', 'agy-sonnet', 'agy-opus'],
  conditionalAgy: ['argon', 'krypton', 'neon', 'carbon', 'titanium', 'helium', 'agy-sonnet', 'agy-opus'],
  muse: ['wonder', 'wonder-full', 'spark'],
  optIn: ['pro', 'flash', 'argon', 'carbon', 'hydrogen'], // Hydrogen: USER 2026-12-22 m6d3676ab0671
  listed: ['fable', 'mythos', 'opus', 'sonnet', 'haiku', 'astra', 'sol', 'terra', 'gpt-reserve', 'luna',
    'agy-opus', 'agy-sonnet', 'carbon', 'titanium', 'neon', 'pro', 'argon', 'krypton', 'flash', 'hydrogen', 'helium',
    'wonder-full', 'wonder', 'spark'],
  letters: { haiku: 'H', sonnet: 'S', opus: 'O', fable: 'F', mythos: 'M', 'gpt-reserve': 'R', luna: 'L', terra: 'T', sol: 'S', astra: 'A',
    flash: 'F', hydrogen: 'H', helium: 'E', pro: 'P', argon: 'A', krypton: 'K', neon: 'N', carbon: 'C', titanium: 'T',
    'agy-sonnet': 'S', 'agy-opus': 'O', wonder: 'W', 'wonder-full': 'F', spark: 'S', project: '▣' },
  seats: { haiku: 0.5, sonnet: 2, opus: 4, fable: 8, mythos: 8, 'gpt-reserve': 0.2, luna: 0.1, terra: 1, sol: 2, astra: 8,
    flash: 1, hydrogen: 1, helium: 1, pro: 2, argon: 2, krypton: 2, neon: 3, carbon: 4, titanium: 4, 'agy-sonnet': 2, 'agy-opus': 4,
    wonder: 4, 'wonder-full': 10, spark: 2 },
  versions: { haiku: ['5.5', '4.5'], opus: ['5.6', '5.5', '5', '4.8'], sonnet: ['5.6', '5.5', '5'], fable: ['5.2', '5.1', '5'],
    mythos: ['5.2', '5.1', '5'], flash: ['3.8', '3.7', '3.6'], astra: ['6.3', '6.2', '6'], sol: ['6.2', '6.1', '6', '5.6'],
    terra: ['6.1', '5.6'], luna: ['6', '5.6'], spark: ['1.3', '1.2'] },
}
const now = () => ({
  tiers: [...TIERS], conditionalClaude: [...CONDITIONAL_CLAUDE_TIERS], codex: [...CODEX_TIERS], codexAlways: [...CODEX_ALWAYS_TIERS],
  legacyCodex: [...LEGACY_CODEX_TIERS], agy: [...ANTIGRAVITY_TIERS], conditionalAgy: [...CONDITIONAL_ANTIGRAVITY_TIERS],
  muse: [...MUSE_TIERS], optIn: [...OPT_IN_LEGACY_TIERS], listed: [...ALL_TIERS], letters: { ...TIER_LETTER },
  seats: { ...ALL_TIER_SEAT }, versions: { ...MODEL_VERSIONS },
})

test('the shipped list gives the UI exactly the tables it had, before and after the engine sends it', (t) => {
  // as loaded, before any reset
  assert.deepEqual(now(), BEFORE)
  fresh(t)
  const shipped = shippedPayload()
  assert.equal(shipped.tiers.length, 24)

  // Directly check parsed tier/version/color/availability/legacy payload entries from shipped_catalog.json.
  const byId = (id: string): CatalogTierEntry => {
    const found = shipped.tiers.find((entry) => entry.tier === id)
    assert.ok(found, `missing shipped tier ${id}`)
    return found
  }
  const opus = byId('opus')
  assert.equal(opus.model, 'claude-opus-5-6')
  assert.deepEqual(opus.versions, ['5.6', '5.5', '5', '4.8'])
  assert.equal(opus.allow_version_pin, true)
  assert.deepEqual(opus.color, { hex: '#dcb0f5' })
  assert.equal(opus.conditional, false)
  assert.equal(opus.setting_gated, false)
  assert.equal(opus.legacy, 'none')
  assert.equal(opus.effective_legacy, 'none')

  const mythos = byId('mythos')
  assert.deepEqual(mythos.versions, ['5.2', '5.1', '5'])
  assert.deepEqual(mythos.color, { hex: '#785a20', backing: '#f6e6cf' })
  assert.equal(mythos.conditional, true)
  assert.equal(mythos.exclude_from_autopsy, true)

  const reserve = byId('gpt-reserve')
  assert.equal(reserve.model, 'gpt-reserve')
  assert.deepEqual(reserve.versions, [])
  assert.equal(reserve.legacy, 'hard')
  assert.equal(reserve.effective_legacy, 'hard')

  for (const id of ['pro', 'flash', 'hydrogen']) {
    const entry = byId(id)
    assert.equal(entry.conditional, false, id)
    assert.equal(entry.legacy, 'opt_in', id)
    assert.equal(entry.effective_legacy, 'opt_in', id)
  }
  for (const id of ['argon', 'carbon']) {
    const entry = byId(id)
    assert.equal(entry.conditional, true, id)
    assert.equal(entry.legacy, 'opt_in', id)
    assert.equal(entry.effective_legacy, 'opt_in', id)
  }
  assert.equal(byId('titanium').conditional, true)
  assert.deepEqual(byId('titanium').color, { hex: '#a7b0b9', light_backing: '#313131', light_backing_scope: 'hire' })
  assert.equal(byId('wonder-full').conditional, true)
  assert.deepEqual(byId('wonder-full').color, { hex: '#80b8ff', light_backing: '#313131', light_backing_scope: 'token_and_hire' })
  for (const id of ['agy-sonnet', 'agy-opus']) {
    const entry = byId(id)
    assert.equal(entry.group, 'claude', id)
    assert.equal(entry.allow_version_pin, false, id)
    assert.equal(entry.conditional, false, id)
    assert.equal(entry.setting_gated, true, id)
  }

  setCatalogTiers(shipped)

  assert.deepEqual(now(), BEFORE)
  assert.equal(document.getElementById('orgtree-catalog-tiers'), null, 'the shipped tiers keep the stylesheet they had')
  assert.deepEqual(optInLegacyDisplayNames(), ['Gemini Pro', 'Gemini Flash', 'Gemini Argon', 'Gemini Carbon', 'Gemini Hydrogen'])
  assert.equal(MODEL_VERSIONS['agy-opus'], undefined, 'fixed-version Antigravity Claude has no version picker')
  assert.equal(MODEL_VERSIONS['agy-sonnet'], undefined, 'fixed-version Antigravity Claude has no version picker')
  assert.equal(MODEL_VERSIONS.hydrogen, undefined, 'single-version tier has no version picker')
  assert.equal(MODEL_VERSIONS['gpt-reserve'], undefined, 'unversioned hard-legacy tier has no version picker')
  assert.equal(tierLabel('agy-sonnet'), 'sonnet (antigravity)')
  assert.equal(tierLabel('agy-opus'), 'opus (antigravity)')
  assert.equal(isAntigravityClaudeTier('agy-opus'), true)
  assert.equal(isAntigravityClaudeTier('neon'), false)
  assert.equal(
    antigravityTierOffer({ ...ON, offeredTiers: ['hydrogen'] }, 'agy-opus'),
    'hide',
    'setting-gated Antigravity Claude tiers must stay hidden until offered by the providers payload',
  )
  assert.equal(TIER_LETTER.project, '▣')

  const shippedCss = catalogTierCss(shipped.tiers)
  assert.match(shippedCss, /--tier-opus:#dcb0f5;/)
  assert.match(shippedCss, /--tier-mythos:#785a20;--tier-mythos-backing:#f6e6cf;/)
  assert.match(shippedCss, /--tier-hydrogen:#f7fff0;/)
  assert.match(shippedCss, /--tier-wonder-full:#80b8ff;/)
})

test('custom tier and added model version hydrate pickers, CSS, and preserve OpenRouter and LM server registries', (t) => {
  fresh(t)
  const shipped = shippedPayload()
  const overlayTiers: CatalogTierEntry[] = shipped.tiers.map((entry) =>
    entry.tier === 'opus'
      ? { ...entry, model: 'claude-opus-5-7', versions: ['5.7', ...entry.versions] }
      : entry,
  )
  overlayTiers.push(
    {
      tier: 'nova',
      provider: 'claude',
      seat: 6,
      letter: 'V',
      display_family: 'Claude Nova',
      label: 'nova (custom)',
      group: null,
      default_order: 100,
      model: 'claude-nova-1',
      versions: ['1', '0.9'],
      allow_version_pin: true,
      color: { hex: '#101010', accent: '#33ccff' },
      css_aliases: [],
      context: 500000,
      conditional: false,
      setting_gated: false,
      legacy: 'none',
      effective_legacy: 'none',
      exclude_from_autopsy: false,
    },
    {
      tier: 'xenon',
      provider: 'google',
      seat: 5,
      letter: 'X',
      display_family: 'Gemini Xenon',
      label: null,
      group: 'gemini',
      default_order: 100,
      model: 'gemini-5-xenon',
      versions: ['5'],
      allow_version_pin: true,
      color: { hex: '#f4f9ff', light_backing: '#313131', light_backing_scope: 'token_and_hire' },
      css_aliases: [],
      context: 1000000,
      conditional: true,
      setting_gated: false,
      legacy: 'none',
      effective_legacy: 'none',
      exclude_from_autopsy: false,
    },
  )

  const providersPayload: ProvidersPayload = {
    catalog: { ...shipped, source: 'overlay', tiers: overlayTiers },
    providers: [
      {
        id: 'openrouter',
        label: 'OpenRouter',
        cli: 'openrouter',
        tiers: [{
          tier: 'or-demo-model',
          provider: 'openrouter',
          letter: 'D',
          seat: 1,
          model: 'vendor/demo-model',
          color: '#44aaee',
        }],
        status: { installed: true, connected: true, key_set: true },
        hire_enabled: true,
        user_enabled: true,
        reason: null,
      },
      {
        id: 'langserver',
        label: 'Language model servers',
        cli: 'language model server',
        tiers: [{
          tier: 'ls-local-qwen',
          provider: 'langserver',
          letter: 'Q',
          seat: 0,
          model: 'qwen3:8b',
        }],
        status: { installed: true, connected: true },
        hire_enabled: true,
        user_enabled: true,
        reason: null,
      },
    ],
  }
  syncProviderRegistries(providersPayload)

  // Added Opus version appears at head of MODEL_VERSIONS while preserving existing pins.
  assert.deepEqual(MODEL_VERSIONS.opus, ['5.7', '5.6', '5.5', '5', '4.8'])
  assert.equal(blankVersionLabel('opus'), 'latest (5.7)')
  assert.deepEqual(versionScopePayload({ tier: 'opus', switching: false, edited: true, version: '5.7' }), { model_version: '5.7' })
  assert.deepEqual(versionScopePayload({ tier: 'opus', switching: false, edited: true, version: '5.5' }), { model_version: '5.5' })

  // Custom Claude and Google tiers register letters, seats, labels, ordering, and providers.
  assert.equal(TIER_LETTER.nova, 'V')
  assert.equal(TIER_LETTER.xenon, 'X')
  assert.equal(ALL_TIER_SEAT.nova, 6)
  assert.equal(ALL_TIER_SEAT.xenon, 5)
  assert.equal(providerOf('nova'), 'claude')
  assert.equal(providerOf('xenon'), 'google')
  assert.equal(tierLabel('nova'), 'nova (custom)')
  assert.deepEqual(MODEL_VERSIONS.nova, ['1', '0.9'])
  assert.deepEqual(versionScopePayload({ tier: 'nova', switching: false, edited: true, version: '0.9' }), { model_version: '0.9' })
  assert.equal(MODEL_VERSIONS.xenon, undefined, 'single-version custom tier hides version picker')
  assert.equal(CONDITIONAL_ANTIGRAVITY_TIERS.includes('xenon'), true)
  assert.equal(orderAntigravityTiers(['hydrogen', 'xenon', 'agy-opus'], (id) => ALL_TIER_SEAT[id] ?? 0, 'desc')[0], 'agy-opus')
  assert.equal(orderAntigravityTiers(['hydrogen', 'xenon', 'agy-opus'], (id) => ALL_TIER_SEAT[id] ?? 0, 'desc')[1], 'xenon')

  // Hire choices include custom tiers (and dynamic OpenRouter / LM server registries stay intact).
  const choices = hireTierChoices({
    claudeHire: ON,
    antigravityHire: { enabled: true, installed: true, reason: null, offeredTiers: ['hydrogen', 'xenon'] },
    openrouterHire: ON,
    langserverHire: ON,
  }).map((c) => c.tier)
  assert.equal(choices.includes('nova'), true)
  assert.equal(choices.includes('xenon'), true)
  assert.equal(choices.includes('or-demo-model'), true, 'OpenRouter dynamic registry must remain intact')
  assert.equal(choices.includes('ls-local-qwen'), true, 'LM server dynamic registry must remain intact')
  assert.equal(TIER_LETTER['or-demo-model'], 'D')
  assert.equal(TIER_LETTER['ls-local-qwen'], 'Q')

  const injected = document.getElementById('orgtree-catalog-tiers')?.textContent ?? ''
  assert.ok(injected.includes('--tier-nova:') && injected.includes('--tier-xenon:'), 'the added tiers are drawn')
  assert.equal(injected.includes('--tier-opus:'), false, 'a shipped tier with its own colour is left to the stylesheet')

  // Generated CSS covers dark inversion + accent (nova) and light-theme backing (xenon).
  const css = catalogTierCss(overlayTiers)
  assert.match(css, /--tier-nova:#101010;/)
  assert.match(css, /\.tier\.t-nova\{color:var\(--ink-strong\);background:var\(--tier-nova\);border-color:#33ccff\}/)
  assert.match(css, /--tier-xenon:#f4f9ff;/)
  assert.match(css, /:root:is\(\.contrast-light,\.contrast-solarized-light\) :is\(\.tier\.t-xenon,\.hsof button\.t-xenon\)\{color:var\(--tier-xenon\);background:#313131\}/)

  // Autopsy selector includes custom non-excluded tier and still excludes fable/mythos.
  const autopsy = availableAutopsyModels(null)
  const claudeModels = autopsy[0]!.models.map((m) => m.tier)
  assert.equal(claudeModels.includes('nova'), true)
  assert.equal(claudeModels.includes('fable'), false)
  assert.equal(claudeModels.includes('mythos'), false)
})

test('conditional legacy status flips live from providers catalog payload', (t) => {
  fresh(t)
  const shipped = shippedPayload()
  const neonLegacy: CatalogPayload = {
    ...shipped,
    source: 'overlay',
    tiers: shipped.tiers.map((entry) =>
      entry.tier === 'neon' ? { ...entry, legacy: 'conditional', effective_legacy: 'opt_in' } : entry,
    ),
  }
  setCatalogTiers(neonLegacy)
  assert.equal(isOptInLegacy('neon'), true)
  assert.equal(optInLegacyHidden('neon'), true)
  assert.equal(legacyMark('neon'), ' · legacy')
  assert.deepEqual(
    optInLegacyDisplayNames(),
    ['Gemini Pro', 'Gemini Flash', 'Gemini Argon', 'Gemini Carbon', 'Gemini Hydrogen', 'Gemini Neon'],
  )

  // Flipping back to non-legacy clears it cleanly.
  const neonActive: CatalogPayload = {
    ...shipped,
    source: 'overlay',
    tiers: shipped.tiers.map((entry) =>
      entry.tier === 'neon' ? { ...entry, legacy: 'conditional', effective_legacy: 'none' } : entry,
    ),
  }
  setCatalogTiers(neonActive)
  assert.equal(isOptInLegacy('neon'), false)
  assert.equal(optInLegacyHidden('neon'), false)
  assert.equal(legacyMark('neon'), '')
  assert.deepEqual(optInLegacyDisplayNames(), ['Gemini Pro', 'Gemini Flash', 'Gemini Argon', 'Gemini Carbon', 'Gemini Hydrogen'])
})

test('invalid model-catalog.json diagnostics surface in App settings Providers while shipped tiers stay usable', async (t) => {
  fresh(t)
  installFetch(new FakeServer())
  const shipped = shippedPayload()
  const badCatalog: CatalogPayload = {
    ...shipped,
    source: 'shipped_fallback',
    missing: [{ tier: 'nova', why: 'gone', agents: [{ org: 'acme', name: 'ann' }, { org: 'acme', name: 'bob' }] }],
    path: 'S:/orgtree/appdata/model-catalog.json',
    valid: false,
    errors: [
      { path: 'tiers[0] (opus).color', tier: 'opus', message: "invalid color 'not-a-hex'; expected 6-digit hex like #38e8ff" },
      { path: 'tiers[1] (custom).effort.levels[0]', tier: 'custom', message: "unknown effort level 'turbo'" },
    ],
  }
  const claudeProvider: ProviderInfo = {
    id: 'claude',
    label: 'Claude',
    cli: 'claude',
    tiers: [
      {
        tier: 'opus',
        provider: 'claude',
        seat: 4,
        model: 'claude-opus-5-6',
        letter: 'O',
        name: 'Opus',
        display_name: 'Claude Opus 5.6',
        display_versions: { '5.6': 'Claude Opus 5.6', '5.5': 'Claude Opus 5.5', '5': 'Claude Opus 5', '4.8': 'Claude Opus 4.8' },
      },
    ],
    status: { installed: true, connected: true, kind: 'claude' },
    hire_enabled: true,
    user_enabled: true,
    reason: null,
  }
  const payload: ProvidersPayload = { providers: [claudeProvider], catalog: badCatalog }

  const baseFetch = globalThis.fetch
  globalThis.fetch = (async (url: string | URL | Request, init?: RequestInit) => {
    const p = new URL(String(url), 'http://localhost').pathname
    if (p === '/api/providers') {
      return {
        ok: true,
        status: 200,
        headers: new Headers(),
        json: async () => payload,
      } as Response
    }
    if (p === '/api/accounts') {
      return {
        ok: true,
        status: 200,
        headers: new Headers(),
        json: async () => ({ accounts: [] }),
      } as Response
    }
    if (p === '/api/app-settings/runtime') {
      return {
        ok: true,
        status: 200,
        headers: new Headers(),
        json: async () => ({}),
      } as Response
    }
    return baseFetch(url, init)
  }) as typeof fetch
  t.after(() => { globalThis.fetch = baseFetch })

  const view = await mountView(<AccountsPanel toast={noop} close={noop} />, (el) => el)
  t.after(() => view.unmount())
  await inAct(async () => { await flush(10) })

  const banner = view.el.querySelector('[data-testid="model-catalog-errors"]')
  assert.ok(banner, 'Providers settings tab must render model catalog diagnostics banner')
  assert.equal(banner.getAttribute('role'), 'alert')
  const text = banner.textContent ?? ''
  assert.match(text, /The model list file has an error and was not applied\. The models that come with Orgtree are in use\./)
  assert.match(text, /model-catalog\.json/)
  assert.match(text, /tiers\[0\] \(opus\)\.color/)
  assert.match(text, /invalid color 'not-a-hex'/)
  assert.match(text, /unknown effort level 'turbo'/)
  const gone = view.el.querySelector('[data-testid="model-catalog-missing"]')?.textContent ?? ''
  assert.match(gone, /nova: ann \(acme\), bob \(acme\)/, 'the agents that cannot start are named')
  // Shipped tiers and version metadata remain usable underneath the warning.
  assert.ok(view.el.querySelector('.tier.t-opus'), 'shipped Opus tier stays rendered on fallback')
  assert.equal(view.el.querySelector('.acct-provider-tier-model')?.textContent, 'claude-opus-5-6')
  assert.deepEqual(MODEL_VERSIONS.opus, ['5.6', '5.5', '5', '4.8'])
})

test('an agent whose pinned version left the list says so in its tooltip', async (t) => {
  fresh(t)
  const { agentTooltipInfo } = await import('../src/canvas/OrgCanvas')
  const node = { id: 'a', parent: null, state: 'live', tier: 'opus', model_id: 'claude-opus-5-6', children: [], scope: { model_version: '5.7' } }
  const note = "5.7 isn't in the list, running latest (5.6)"
  assert.equal(agentTooltipInfo({ ...node, model_version_note: note } as never)?.title, `claude-opus-5-6 · ${note}`)
  assert.equal(agentTooltipInfo(node as never)?.title, 'claude-opus-5-6')
})
