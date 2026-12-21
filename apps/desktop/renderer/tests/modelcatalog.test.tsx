import { FakeServer, flush, inAct, installFetch, mountView } from './harness'
import test from 'node:test'
import type { TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import path from 'node:path'
import {
  ALL_TIER_SEAT, ANTIGRAVITY_TIERS, ANTIGRAVITY_TIERS_LISTED, antigravityTierOffer,
  availableAutopsyModels, catalogTierCss, CODEX_ALWAYS_TIERS, CODEX_TIERS, CODEX_TIERS_LISTED,
  CONDITIONAL_ANTIGRAVITY_TIERS, CONDITIONAL_CLAUDE_TIERS, hireTierChoices, isOptInLegacy,
  LEGACY_CODEX_TIERS, legacyMark, MODEL_VERSIONS, MUSE_TIERS, MUSE_TIERS_LISTED,
  OPT_IN_LEGACY_TIERS, optInLegacyDisplayNames, optInLegacyHidden, orderAntigravityTiers,
  providerOf, resetCatalogToShipped, setCatalogTiers, setLangServerTiers,
  setOfferedConditionalTiers, setOpenRouterTiers, setShowLegacyModelsOn,
  syncProviderRegistries, TIER_LETTER, tierLabel, TIERS, TIERS_LISTED,
} from '../src/canvas/shared'
import type { HireState } from '../src/canvas/shared'
import { clearProviderDiscovery } from '../src/api'
import { blankVersionLabel, versionScopePayload } from '../src/canvas/modelversion'
import { isAntigravityClaudeTier } from '../src/canvas/agytransport'
import { AccountsPanel } from '../src/canvas/accounts'
import type {
  CatalogColorSpec, CatalogPayload, CatalogTierEntry, ProviderInfo, ProvidersPayload,
} from '../src/types'

declare const __SRC_DIR__: string
const noop = () => {}
const ON: HireState = { enabled: true, installed: true, reason: null }
const HEX_RE = /^#[0-9a-fA-F]{6}$/

type ShippedProvider = 'claude' | 'openai' | 'google' | 'muse'
type ShippedColor = string | CatalogColorSpec
type ShippedAvailability =
  | { mode: 'always' }
  | { mode: 'provider_listed'; match?: 'exact' | 'agy_name_part'; name_part?: string }
  | { mode: 'setting'; setting: 'antigravity_claude_enabled' }
type ShippedLegacy =
  | 'none'
  | 'opt_in'
  | 'hard'
  | { mode: 'conditional'; then: 'opt_in' | 'hard'; when: Record<string, unknown> }
interface ShippedVersionEntry {
  key: string
  model: string
  fast_mode?: boolean
}
interface ShippedTierRow {
  tier: string
  provider: ShippedProvider
  seat: number
  letter: string
  display_family: string
  label?: string | null
  group?: string | null
  default_order?: number
  model: string
  versions?: ShippedVersionEntry[]
  allow_version_pin?: boolean
  color: ShippedColor
  css_aliases?: string[]
  context?: number | null
  availability: ShippedAvailability
  legacy: ShippedLegacy
  exclude_from_autopsy?: boolean
}
interface ShippedCatalogFile {
  schema_version: number
  mode?: string
  provider_groups?: Record<string, string[]>
  tiers: ShippedTierRow[]
}

function normalizeColor(tier: string, raw: ShippedColor): CatalogColorSpec {
  if (typeof raw === 'string') {
    assert.match(raw, HEX_RE, `${tier}.color must be #rrggbb`)
    return { hex: raw.toLowerCase() }
  }
  assert.match(raw.hex, HEX_RE, `${tier}.color.hex must be #rrggbb`)
  const out: CatalogColorSpec = { hex: raw.hex.toLowerCase() }
  if (raw.backing !== undefined) {
    assert.match(raw.backing, HEX_RE, `${tier}.color.backing must be #rrggbb`)
    out.backing = raw.backing.toLowerCase()
  }
  if (raw.accent !== undefined) {
    assert.match(raw.accent, HEX_RE, `${tier}.color.accent must be #rrggbb`)
    out.accent = raw.accent.toLowerCase()
  }
  if (raw.light_backing !== undefined) {
    assert.match(raw.light_backing, HEX_RE, `${tier}.color.light_backing must be #rrggbb`)
    out.light_backing = raw.light_backing.toLowerCase()
    out.light_backing_scope = raw.light_backing_scope ?? 'hire'
  }
  return out
}

function normalizeAvailability(
  tier: string,
  raw: ShippedAvailability,
): { conditional: boolean; setting_gated: boolean } {
  if (raw.mode === 'always') {
    return { conditional: false, setting_gated: false }
  }
  if (raw.mode === 'provider_listed') {
    const match = raw.match ?? 'exact'
    assert.ok(
      match === 'exact' || match === 'agy_name_part',
      `${tier}.availability.match must be exact or agy_name_part`,
    )
    if (match === 'agy_name_part') {
      assert.equal(typeof raw.name_part, 'string', `${tier}.availability.name_part must be a string`)
      assert.ok((raw.name_part ?? '').length > 0, `${tier}.availability.name_part must be non-empty`)
    }
    return { conditional: true, setting_gated: false }
  }
  if (raw.mode === 'setting') {
    assert.equal(raw.setting, 'antigravity_claude_enabled', `${tier}.availability.setting mismatch`)
    return { conditional: false, setting_gated: true }
  }
  throw new Error(`unexpected availability mode on ${tier}: ${JSON.stringify(raw)}`)
}

function normalizeLegacy(
  tier: string,
  raw: ShippedLegacy,
): Pick<CatalogTierEntry, 'legacy' | 'effective_legacy'> {
  if (raw === 'none' || raw === 'opt_in' || raw === 'hard') {
    return { legacy: raw, effective_legacy: raw }
  }
  if (raw && typeof raw === 'object' && raw.mode === 'conditional') {
    assert.ok(raw.then === 'opt_in' || raw.then === 'hard', `${tier}.legacy.then must be opt_in or hard`)
    return { legacy: 'conditional', effective_legacy: 'none' }
  }
  throw new Error(`unexpected legacy rule on ${tier}: ${JSON.stringify(raw)}`)
}

/** Project engine/rs/orgtree-engine/src/providers/shipped_catalog.json into the
 *  exact CatalogPayload shape emitted by Catalog::payload(&RuntimeFacts::default()). */
function loadShippedCatalogPayload(): CatalogPayload {
  const rawPath = path.resolve(
    __SRC_DIR__,
    '..', '..', '..', '..', 'engine', 'rs', 'orgtree-engine', 'src', 'providers', 'shipped_catalog.json',
  )
  const raw = JSON.parse(readFileSync(rawPath, 'utf8')) as ShippedCatalogFile
  assert.equal(raw.schema_version, 1)
  assert.equal(raw.mode, 'overlay')
  const tiers: CatalogTierEntry[] = raw.tiers.map((t) => {
    const group = t.group ?? (t.provider === 'google' ? 'gemini' : null)
    const isAgyClaude = t.provider === 'google' && group === 'claude'
    const versions = (t.versions ?? []).map((v) => {
      assert.equal(typeof v.key, 'string')
      assert.equal(typeof v.model, 'string')
      assert.ok(v.key.length > 0 && v.model.length > 0)
      return v.key
    })
    if (t.versions && t.versions.length > 0) {
      assert.equal(t.versions[0]!.model, t.model, `${t.tier}.versions[0].model must match model`)
    }
    const avail = normalizeAvailability(t.tier, t.availability)
    const legacy = normalizeLegacy(t.tier, t.legacy)
    return {
      tier: t.tier,
      provider: t.provider,
      seat: t.seat,
      letter: t.letter,
      display_family: t.display_family,
      label: t.label ?? null,
      group,
      default_order: t.default_order ?? 100,
      model: t.model,
      versions,
      allow_version_pin: t.allow_version_pin ?? !isAgyClaude,
      color: normalizeColor(t.tier, t.color),
      css_aliases: t.css_aliases ?? [],
      context: t.context ?? null,
      conditional: avail.conditional,
      setting_gated: avail.setting_gated,
      legacy: legacy.legacy,
      effective_legacy: legacy.effective_legacy,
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

test('hydrating the full 24-tier shipped catalog preserves exact order, letters, versions, labels and legacy defaults', (t) => {
  fresh(t)
  const before = {
    tiers: [...TIERS],
    tiersListed: [...TIERS_LISTED],
    conditionalClaude: [...CONDITIONAL_CLAUDE_TIERS],
    codex: [...CODEX_TIERS],
    codexListed: [...CODEX_TIERS_LISTED],
    codexAlways: [...CODEX_ALWAYS_TIERS],
    legacyCodex: [...LEGACY_CODEX_TIERS],
    agy: [...ANTIGRAVITY_TIERS],
    agyListed: [...ANTIGRAVITY_TIERS_LISTED],
    conditionalAgy: [...CONDITIONAL_ANTIGRAVITY_TIERS].sort(),
    muse: [...MUSE_TIERS],
    museListed: [...MUSE_TIERS_LISTED],
    optIn: [...OPT_IN_LEGACY_TIERS],
    legacyNames: optInLegacyDisplayNames(),
    versions: Object.fromEntries(Object.entries(MODEL_VERSIONS).map(([k, v]) => [k, [...v]])),
  }
  const shipped = loadShippedCatalogPayload()
  assert.equal(shipped.tiers.length, 24)

  // Directly check parsed tier/version/color/availability/legacy payload entries from shipped_catalog.json.
  const byId = (id: string): CatalogTierEntry => {
    const found = shipped.tiers.find((entry) => entry.tier === id)
    assert.ok(found, `missing shipped tier ${id}`)
    return found
  }
  const opus = byId('opus')
  assert.equal(opus.model, 'claude-opus-5-5')
  assert.deepEqual(opus.versions, ['5.5', '5', '4.8'])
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

  for (const id of ['pro', 'flash']) {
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

  assert.deepEqual([...TIERS], before.tiers)
  assert.deepEqual([...TIERS_LISTED], before.tiersListed)
  assert.deepEqual([...CONDITIONAL_CLAUDE_TIERS], before.conditionalClaude)
  assert.deepEqual([...CODEX_TIERS], before.codex)
  assert.deepEqual([...CODEX_TIERS_LISTED], before.codexListed)
  assert.deepEqual([...CODEX_ALWAYS_TIERS], before.codexAlways)
  assert.deepEqual([...LEGACY_CODEX_TIERS], before.legacyCodex)
  assert.deepEqual([...ANTIGRAVITY_TIERS], before.agy)
  assert.deepEqual([...ANTIGRAVITY_TIERS_LISTED], before.agyListed)
  assert.deepEqual([...CONDITIONAL_ANTIGRAVITY_TIERS].sort(), before.conditionalAgy)
  assert.deepEqual([...MUSE_TIERS], before.muse)
  assert.deepEqual([...MUSE_TIERS_LISTED], before.museListed)
  assert.deepEqual([...OPT_IN_LEGACY_TIERS], before.optIn)
  assert.deepEqual(optInLegacyDisplayNames(), ['Gemini Pro', 'Gemini Flash', 'Gemini Argon', 'Gemini Carbon'])
  assert.deepEqual(MODEL_VERSIONS, before.versions)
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
  assert.deepEqual(MODEL_VERSIONS.opus, ['5.6', '5.5', '5', '4.8'])
  assert.equal(blankVersionLabel('opus'), 'latest (5.6)')
  assert.deepEqual(versionScopePayload({ tier: 'opus', switching: false, edited: true, version: '5.6' }), { model_version: '5.6' })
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
        model: 'claude-opus-5-5',
        letter: 'O',
        name: 'Opus',
        display_name: 'Claude Opus 5.5',
        display_versions: { '5.5': 'Claude Opus 5.5', '5': 'Claude Opus 5', '4.8': 'Claude Opus 4.8' },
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
  assert.match(text, /Model catalog configuration error/i)
  assert.match(text, /model-catalog\.json/)
  assert.match(text, /tiers\[0\] \(opus\)\.color/)
  assert.match(text, /invalid color 'not-a-hex'/)
  assert.match(text, /unknown effort level 'turbo'/)
  // Shipped tiers and version metadata remain usable underneath the warning.
  assert.ok(view.el.querySelector('.tier.t-opus'), 'shipped Opus tier stays rendered on fallback')
  assert.equal(view.el.querySelector('.acct-provider-tier-model')?.textContent, 'claude-opus-5-5')
  assert.deepEqual(MODEL_VERSIONS.opus, ['5.5', '5', '4.8'])
})
