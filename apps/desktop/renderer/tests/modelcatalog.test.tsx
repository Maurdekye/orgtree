import { FakeServer, flush, installFetch, mountView } from './harness'
import test from 'node:test'
import type { TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import path from 'node:path'
import {
  ALL_TIER_SEAT, ANTIGRAVITY_TIERS, ANTIGRAVITY_TIERS_LISTED, availableAutopsyModels,
  catalogTierCss, CODEX_TIERS, CODEX_TIERS_LISTED, CONDITIONAL_ANTIGRAVITY_TIERS,
  hireTierChoices, isOptInLegacy, legacyMark, MODEL_VERSIONS, MUSE_TIERS, MUSE_TIERS_LISTED,
  OPT_IN_LEGACY_TIERS, optInLegacyDisplayNames, optInLegacyHidden, orderAntigravityTiers,
  providerOf, resetCatalogToShipped, setCatalogTiers, setShowLegacyModelsOn,
  syncProviderRegistries, TIER_LETTER, tierLabel, TIERS, TIERS_LISTED,
} from '../src/canvas/shared'
import type { HireState } from '../src/canvas/shared'
import { blankVersionLabel } from '../src/canvas/modelversion'
import { isAntigravityClaudeTier } from '../src/canvas/agytransport'
import { AccountsPanel } from '../src/canvas/accounts'
import type { CatalogPayload, CatalogTierEntry, ProviderInfo } from '../src/types'

declare const __SRC_DIR__: string
const noop = () => {}
const ON: HireState = { enabled: true, installed: true, reason: null }

function loadShippedCatalogPayload(): CatalogPayload {
  const rawPath = path.resolve(
    __SRC_DIR__,
    '..', '..', '..', '..', 'engine', 'rs', 'orgtree-engine', 'src', 'providers', 'shipped_catalog.json',
  )
  const raw = JSON.parse(readFileSync(rawPath, 'utf8')) as {
    schema_version: number
    provider_groups?: Record<string, string[]>
    tiers: Array<{
      tier: string
      provider: 'claude' | 'openai' | 'google' | 'muse'
      seat: number
      letter: string
      display_family: string
      label?: string
      group?: string
      default_order: number
      model: string
      versions?: Array<{ key: string; model: string }>
      allow_version_pin?: boolean
      color: { hex: string; backing?: string; accent?: string; light_backing?: string; light_backing_scope?: 'hire' | 'token_and_hire' }
      css_aliases?: string[]
      context?: number
      availability?: { mode: string }
      legacy?: { mode: string; then?: string }
      exclude_from_autopsy?: boolean
    }>
  }
  const tiers: CatalogTierEntry[] = raw.tiers.map((t) => {
    const legacyMode = t.legacy?.mode ?? 'none'
    const eff: 'none' | 'opt_in' | 'hard' = legacyMode === 'opt_in' ? 'opt_in' : legacyMode === 'hard' ? 'hard' : 'none'
    return {
      tier: t.tier,
      provider: t.provider,
      seat: t.seat,
      letter: t.letter,
      display_family: t.display_family,
      label: t.label ?? null,
      group: t.group ?? null,
      default_order: t.default_order,
      model: t.model,
      versions: (t.versions ?? []).map((v) => v.key),
      allow_version_pin: t.allow_version_pin ?? true,
      color: t.color,
      css_aliases: t.css_aliases ?? [],
      context: t.context ?? null,
      conditional: (t.availability?.mode ?? 'always') === 'provider_listed_exact'
        || (t.availability?.mode ?? 'always') === 'agy_name_part',
      setting_gated: (t.availability?.mode ?? 'always') === 'setting',
      legacy: (legacyMode === 'opt_in' || legacyMode === 'hard' || legacyMode === 'conditional' ? legacyMode : 'none'),
      effective_legacy: eff,
      exclude_from_autopsy: Boolean(t.exclude_from_autopsy),
    }
  })
  return {
    schema_version: raw.schema_version,
    path: null,
    source: 'shipped',
    valid: true,
    errors: [],
    provider_groups: raw.provider_groups,
    tiers,
  }
}

function fresh(t: TestContext) {
  localStorage.clear()
  setShowLegacyModelsOn(false)
  resetCatalogToShipped()
  t.after(() => {
    resetCatalogToShipped()
    setShowLegacyModelsOn(false)
    localStorage.clear()
  })
}

test('hydrating the full 24-tier shipped catalog preserves exact order, letters, versions, labels and legacy defaults', (t) => {
  fresh(t)
  const before = {
    tiers: [...TIERS],
    tiersListed: [...TIERS_LISTED],
    codex: [...CODEX_TIERS],
    codexListed: [...CODEX_TIERS_LISTED],
    agy: [...ANTIGRAVITY_TIERS],
    agyListed: [...ANTIGRAVITY_TIERS_LISTED],
    muse: [...MUSE_TIERS],
    museListed: [...MUSE_TIERS_LISTED],
    optIn: [...OPT_IN_LEGACY_TIERS],
    legacyNames: optInLegacyDisplayNames(),
    opusVersions: [...(MODEL_VERSIONS.opus ?? [])],
  }
  const shipped = loadShippedCatalogPayload()
  assert.equal(shipped.tiers.length, 24)
  setCatalogTiers(shipped)

  assert.deepEqual([...TIERS], before.tiers)
  assert.deepEqual([...TIERS_LISTED], before.tiersListed)
  assert.deepEqual([...CODEX_TIERS], before.codex)
  assert.deepEqual([...CODEX_TIERS_LISTED], before.codexListed)
  assert.deepEqual([...ANTIGRAVITY_TIERS], before.agy)
  assert.deepEqual([...ANTIGRAVITY_TIERS_LISTED], before.agyListed)
  assert.deepEqual([...MUSE_TIERS], before.muse)
  assert.deepEqual([...MUSE_TIERS_LISTED], before.museListed)
  assert.deepEqual([...OPT_IN_LEGACY_TIERS], before.optIn)
  assert.deepEqual(optInLegacyDisplayNames(), ['Gemini Pro', 'Gemini Flash', 'Gemini Argon', 'Gemini Carbon'])
  assert.deepEqual(MODEL_VERSIONS.opus, before.opusVersions)
  assert.equal(MODEL_VERSIONS['agy-opus'], undefined, 'fixed-version Antigravity Claude has no version picker')
  assert.equal(tierLabel('agy-sonnet'), 'sonnet (antigravity)')
  assert.equal(tierLabel('agy-opus'), 'opus (antigravity)')
  assert.equal(isAntigravityClaudeTier('agy-opus'), true)
  assert.equal(isAntigravityClaudeTier('neon'), false)
  assert.equal(TIER_LETTER.project, '▣')
})

test('custom tier and added model version hydrate pickers, CSS, and preserve OpenRouter and LM server registries', (t) => {
  fresh(t)
  const shipped = loadShippedCatalogPayload()
  const overlayTiers: CatalogTierEntry[] = shipped.tiers.map((entry) =>
    entry.tier === 'opus'
      ? { ...entry, model: 'claude-opus-5-6', versions: ['5.6', ...entry.versions] }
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

  syncProviderRegistries({
    catalog: { ...shipped, source: 'overlay', tiers: overlayTiers },
    providers: [
      {
        id: 'openrouter',
        tiers: [{ tier: 'or-demo-model', letter: 'D', seat: 1, model: 'vendor/demo-model', color: '#44aaee' }],
      },
      {
        id: 'langserver',
        tiers: [{ tier: 'ls-local-qwen', letter: 'Q', seat: 0, model: 'qwen3:8b' }],
      },
    ],
  })

  // Added Opus version appears at head of MODEL_VERSIONS while preserving existing pins.
  assert.deepEqual(MODEL_VERSIONS.opus, ['5.6', '5.5', '5', '4.8'])
  assert.equal(blankVersionLabel('opus'), 'latest (5.6)')

  // Custom Claude and Google tiers register letters, seats, labels, ordering, and providers.
  assert.equal(TIER_LETTER.nova, 'V')
  assert.equal(TIER_LETTER.xenon, 'X')
  assert.equal(ALL_TIER_SEAT.nova, 6)
  assert.equal(ALL_TIER_SEAT.xenon, 5)
  assert.equal(providerOf('nova'), 'claude')
  assert.equal(providerOf('xenon'), 'google')
  assert.equal(tierLabel('nova'), 'nova (custom)')
  assert.deepEqual(MODEL_VERSIONS.nova, ['1', '0.9'])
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
  const shipped = loadShippedCatalogPayload()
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
    ['Gemini Pro', 'Gemini Flash', 'Gemini Argon', 'Gemini Carbon', 'Gemini Neon'],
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
  assert.deepEqual(optInLegacyDisplayNames(), ['Gemini Pro', 'Gemini Flash', 'Gemini Argon', 'Gemini Carbon'])
})

test('invalid model-catalog.json diagnostics surface in App settings Providers while shipped tiers stay usable', async (t) => {
  fresh(t)
  installFetch(new FakeServer())
  const shipped = loadShippedCatalogPayload()
  const badCatalog: CatalogPayload = {
    ...shipped,
    source: 'shipped_fallback',
    path: 'S:/orgtree/appdata/model-catalog.json',
    valid: false,
    errors: [
      { path: '$.tiers[0].color', tier: 'opus', message: "invalid color 'not-a-hex'; expected #rrggbb" },
      { path: '$.tiers[1].effort.levels[0]', tier: 'custom', message: "unknown effort level 'turbo'" },
    ],
  }
  const claudeProvider: ProviderInfo = {
    id: 'claude',
    label: 'Claude',
    cli: 'claude',
    tiers: [
      { tier: 'opus', provider: 'claude', seat: 4, model: 'claude-opus-5-5', letter: 'O', name: 'Opus' },
    ],
    status: { installed: true, connected: true, kind: 'claude' },
    hire_enabled: true,
    user_enabled: true,
    reason: null,
  } as unknown as ProviderInfo

  const baseFetch = globalThis.fetch
  globalThis.fetch = (async (url: string | URL | Request, init?: RequestInit) => {
    const p = new URL(String(url), 'http://localhost').pathname
    if (p === '/api/providers') {
      return {
        ok: true,
        status: 200,
        headers: new Headers(),
        json: async () => ({ providers: [claudeProvider], catalog: badCatalog }),
      } as Response
    }
    return baseFetch(url, init)
  }) as typeof fetch
  t.after(() => { globalThis.fetch = baseFetch })

  const view = await mountView(<AccountsPanel toast={noop} close={noop} />, (el) => el)
  t.after(() => view.unmount())
  await flush()

  const banner = view.el.querySelector('[data-testid="model-catalog-errors"]')
  assert.ok(banner, 'Providers settings tab must render model catalog diagnostics banner')
  assert.equal(banner.getAttribute('role'), 'alert')
  const text = banner.textContent ?? ''
  assert.match(text, /Model catalog configuration error/i)
  assert.match(text, /model-catalog\.json/)
  assert.match(text, /invalid color 'not-a-hex'/)
  assert.match(text, /unknown effort level 'turbo'/)
  // Shipped tiers remain rendered underneath the warning.
  assert.ok(view.el.querySelector('.tier.t-opus'), 'shipped Opus tier stays rendered on fallback')
})
