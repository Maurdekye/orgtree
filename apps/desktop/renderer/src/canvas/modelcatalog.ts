/** The model tiers and versions every window offers, read from ONE list.
 *
 *  `shipped_catalog.json` is the engine's own file (its built-in list is compiled from it), bundled here as what
 *  the UI knows before the engine has answered. The engine then sends the list in effect, the shipped one plus the
 *  user's `model-catalog.json`, as `catalog` in the providers payload. Both go through `catalogTables`, so a tier or
 *  version is never written down a second time in the UI (in 4.14.4 it was, and the pickers said 5.5 while agents ran
 *  5.6). To add a shipped tier or version, edit `shipped_catalog.json` alone. */
import shippedFile from '../../../../../engine/rs/orgtree-engine/src/providers/shipped_catalog.json'
import type { CatalogColorSpec, CatalogPayload, CatalogTierEntry } from '../types'

type Legacy = 'none' | 'opt_in' | 'hard'
/** One row of the file, as far as the UI reads it. The engine validates the file (`providers/catalog.rs`). */
interface FileTier {
  tier: string
  provider: CatalogTierEntry['provider']
  seat: number
  letter: string
  display_family: string
  label?: string | null
  group?: string | null
  default_order?: number
  model: string
  versions?: { key: string }[]
  allow_version_pin?: boolean
  color: string | CatalogColorSpec
  css_aliases?: string[]
  context?: number | null
  availability: { mode: string }
  legacy: Legacy | { mode: string }
  exclude_from_autopsy?: boolean
}

const color = (raw: string | CatalogColorSpec): CatalogColorSpec =>
  typeof raw === 'string' ? { hex: raw }
    : raw.light_backing ? { ...raw, light_backing_scope: raw.light_backing_scope ?? 'hire' } : { ...raw }

/** The file's rows as the engine sends them. A condition on live facts ("legacy while X is offered") reads as not
 *  legacy until the engine has evaluated it. */
const shippedEntry = (t: FileTier): CatalogTierEntry => {
  const legacy = typeof t.legacy === 'string' ? t.legacy : null
  return {
    tier: t.tier, provider: t.provider, seat: t.seat, letter: t.letter, display_family: t.display_family,
    label: t.label ?? null, group: t.group ?? (t.provider === 'google' ? 'gemini' : null),
    default_order: t.default_order ?? 100, model: t.model, versions: (t.versions ?? []).map((v) => v.key),
    allow_version_pin: t.allow_version_pin ?? !(t.provider === 'google' && t.group === 'claude'),
    color: color(t.color), css_aliases: t.css_aliases ?? [], context: t.context ?? null,
    conditional: t.availability.mode === 'provider_listed', setting_gated: t.availability.mode === 'setting',
    legacy: legacy ?? 'conditional', effective_legacy: legacy ?? 'none',
    exclude_from_autopsy: t.exclude_from_autopsy === true,
  }
}

const file = shippedFile as unknown as { schema_version: number; provider_groups?: Record<string, string[]>; tiers: FileTier[] }
export const SHIPPED_CATALOG: CatalogPayload = {
  schema_version: file.schema_version, path: null, source: 'shipped', valid: true, errors: [],
  provider_groups: file.provider_groups, tiers: file.tiers.map(shippedEntry),
}

export const CATALOG_TIER_RE = /^[a-z0-9][a-z0-9-]{0,63}$/
const PROVIDERS = new Set<string>(['claude', 'openai', 'google', 'muse'])
/** A tier the catalog may define: OpenRouter's and the language model servers' have registries of their own, and
 *  `project` is a project node's mark. */
export const isCatalogTier = (t: CatalogTierEntry): boolean =>
  CATALOG_TIER_RE.test(t.tier) && !/^(or|ls)-/.test(t.tier) && t.tier !== 'project' && PROVIDERS.has(t.provider)

// Two lists are shown in the order their tiers joined them; a tier not named here follows in catalog order.
const LEGACY_ORDER = ['pro', 'flash', 'argon', 'carbon', 'hydrogen']
const CONDITIONAL_ORDER = ['argon', 'krypton', 'neon', 'carbon', 'titanium', 'helium']
const known = (first: readonly string[], ids: readonly string[]): string[] =>
  [...first.filter((t) => ids.includes(t)), ...ids.filter((t) => !first.includes(t))]

export interface CatalogTables {
  /** every tier of a provider, in default-pick order */
  family: Record<CatalogTierEntry['provider'], string[]>
  conditionalClaude: string[]
  conditionalGoogle: string[]
  hardLegacy: string[]
  optInLegacy: string[]
  letters: Record<string, string>
  seats: Record<string, number>
  /** only the tiers that offer a choice */
  versions: Record<string, string[]>
  entries: Map<string, CatalogTierEntry>
  googleGroups: string[]
}

export const catalogTables = (catalog: CatalogPayload): CatalogTables => {
  const tiers = catalog.tiers.filter(isCatalogTier)
    .map((t, at) => ({ t, at })).sort((a, b) => a.t.default_order - b.t.default_order || a.at - b.at).map(({ t }) => t)
  const ids = (keep: (t: CatalogTierEntry) => boolean): string[] => tiers.filter(keep).map((t) => t.tier)
  const of = (provider: string): string[] => ids((t) => t.provider === provider)
  return {
    family: { claude: of('claude'), openai: of('openai'), google: of('google'), muse: of('muse') },
    conditionalClaude: ids((t) => t.provider === 'claude' && t.conditional),
    conditionalGoogle: known(CONDITIONAL_ORDER, ids((t) => t.provider === 'google' && (t.conditional || t.setting_gated === true))),
    hardLegacy: ids((t) => t.effective_legacy === 'hard'),
    optInLegacy: known(LEGACY_ORDER, ids((t) => t.effective_legacy === 'opt_in')),
    letters: Object.fromEntries(tiers.map((t) => [t.tier, t.letter])),
    seats: Object.fromEntries(tiers.map((t) => [t.tier, t.seat])),
    versions: Object.fromEntries(tiers.filter((t) => t.allow_version_pin && t.versions.length > 1).map((t) => [t.tier, [...t.versions]])),
    entries: new Map(tiers.map((t) => [t.tier, t])),
    googleGroups: catalog.provider_groups?.google?.length ? [...catalog.provider_groups.google] : ['claude', 'gemini'],
  }
}
export const SHIPPED_TABLES = catalogTables(SHIPPED_CATALOG)

/** The tiers the app's own stylesheet does not draw already: new ones, and shipped ones given another colour. */
export const restyledTiers = (tiers: readonly CatalogTierEntry[]): CatalogTierEntry[] => {
  const look = (t: CatalogTierEntry | undefined) => t && JSON.stringify([
    t.color.hex.toLowerCase(), t.color.backing ?? null, t.color.accent ?? null, t.color.light_backing ?? null,
    t.color.light_backing_scope ?? null, t.css_aliases ?? []])
  return tiers.filter((t) => isCatalogTier(t) && look(t) !== look(SHIPPED_TABLES.entries.get(t.tier)))
}
