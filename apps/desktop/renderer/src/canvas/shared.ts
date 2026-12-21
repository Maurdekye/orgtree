import { useSurfaceDocument } from '../popout'
import { isUserName } from './username'
import { THREAD_CHIP, THREAD_CHIP_LIMIT, THREAD_FOLD, THREAD_FOLD_W } from './hubthreads'
import { FEED_CHIP, FEED_FOLD } from './feedchipids'
import type { ListenerLive } from './listeners'
import { projectBunches, contractBunches, expandBunches, layoutBunchRows } from './projectbunch'
import { creditSegments } from './creditsegments'
import { syncFastModes } from './fastmode'
import { isNoticeRow } from '../events/decode'
// canvas/shared.ts — the split Canvas's leaf module: the canvas view types,
// world-space geometry constants and helpers (layout/flatten/springs math),
// the chat-markdown pipeline (md), and the small shared hooks. Helpers and
// types only — this file imports no components. Extracted verbatim from
// Canvas.tsx in the phase-3 split; all comments ride with their code.

import DOMPurify from 'dompurify'
import { mathMarkdown } from './markdownmath'
import { useEffect, useRef, useState, useSyncExternalStore } from 'react'
// side effect: the document-level "click a markdown image → full-size viewer"
// listener — loaded here because every .md surface renders through this module
import './lightbox'
import { renderHtmlResponses } from './htmlresponse'
// the native bridge, for revealing a local file link in the OS file manager
import { desktop } from '../desktop'
import { remoteHere } from '../remotehere'
import { localFileTitle } from './localfile'
import { isAppPath } from '../../../../../packages/contracts/ui-route'
import { THEME_ACCENTS } from '../../../../../packages/contracts/visual-theme'
import { siblingOrder } from '../treeorder'
import { newHireIndex, type NewHirePosition } from '../hireposition'
import { refreshAgyModels } from '../api'
import { formatLimitWarnings, hireTierLimitWarnings } from './staffingoptions'
import { ringArcCentres } from './ringarcs'
import { settleRingSprings, type SpringRing } from './ringsprings'
import { onLiveBump } from '../livebus'
import { fmtFull, fmtWhen, localizeStamps } from '../timefmt'
import type { DependencyList } from 'react'
import type {
  AccountRegistryRow, ActivityInfo, AskInfo, CacheForecast, CatalogPayload, CatalogTierEntry, CodexRouteInfo, DirGrant, MailEntry, NodeState,
  MuseLoginDoc, MuseModelLevels, NodeStatus, OpRequest, OpResult, PendingSwitch, ProviderInfo, ProviderTier, ReserveInfo,
  ServingAccount, ToolGrant, TreeNode, TreePayload, Watchdog,
} from '../types'

// DOMPurify exports an already-bound instance in the browser, but exports its
// factory when this module is evaluated before a DOM exists (as in the
// renderer test bundle, and in a few preload/import paths). Resolve that
// distinction at use time so every caller can safely share md().
const sanitizeMarkdown = (html: string): string => {
  const candidate = DOMPurify as unknown as {
    sanitize?: (value: string, config: { ADD_TAGS: string[] }) => string
  } & ((window: Window) => { sanitize(value: string, config: { ADD_TAGS: string[] }): string })
  // KaTeX's MathML source annotation is text-only. Preserve it for assistive
  // readers; authored raw HTML has already been escaped by escapeAngles.
  const config = { ADD_TAGS: ['annotation'] }
  return typeof candidate.sanitize === 'function'
    ? candidate.sanitize(html, config)
    : candidate(window).sanitize(html, config)
}

// One display alphabet for every provider-backed tier. Keeping the Codex rows
// out of this shared map made every generic card/header caller fall through to
// `?` even though the hire sheet had a separate Codex-only map.
export const TIER_LETTER: Record<string, string> = {
  haiku: 'H', sonnet: 'S', opus: 'O', fable: 'F', mythos: 'M',
  'gpt-reserve': 'R', luna: 'L', terra: 'T', sol: 'S', astra: 'A',
  // flash shares F with fable by the same accepted collision as sol/sonnet's
  // S — the chip class carries the family
  // hydrogen shares H with haiku, the same accepted collision
  flash: 'F', hydrogen: 'H', helium: 'E', pro: 'P', argon: 'A', krypton: 'K', neon: 'N', carbon: 'C', titanium: 'T',
  'agy-sonnet': 'S', 'agy-opus': 'O',
  wonder: 'W', 'wonder-full': 'F', spark: 'S',
  // a project node's sentinel tier (docs/rust-engine/PROJECT-NODES.md): not a
  // model, so a square mark wherever a row draws a node's tier chip
  project: '▣',
}
export const TIERS = ['haiku', 'sonnet', 'opus', 'fable', 'mythos']
/** seat cost per tier — mirrors ledger.TIERS. One table; the
 *  frontend had four copies of this before. Fable costs 8 (user 2026-11-13 md539ddd936f9).
 *  Mythos (USER 2026-11-19 m4f7e7e8c6694): 8, by the input-price rule ($8 per million, measured 2026-11-19),
 *  level with Fable 5.2, the same model. Declared after Fable: equal seats keep this order where tiers are listed. */
export const TIER_SEAT: Record<string, number> =
  { haiku: 0.5, sonnet: 2, opus: 4, fable: 8, mythos: 8 }
/** Claude tiers offered only while a signed-in Claude login provides them (USER 2026-11-19 m8c9e34510689 "only
 *  show it if mythos is provided by a signed in claude account"): the engine lists the tier in the Claude
 *  provider's payload rows only while a login's own CLI lists the model. No row, no offer. Mirrors the catalog's
 *  `conditional` Claude rows. */
export const CONDITIONAL_CLAUDE_TIERS = ['mythos']
/** Model VERSIONS inside a tier — mirrors ledger.MODEL_VERSIONS. A version is
 *  a subcategory of the tier (user ruling 2026-08-04): it never changes the
 *  seat cost and never appears as a chip, only in the gear. A tier absent
 *  here, or present with one entry, offers no choice.
 *  ⚠ ORDER IS THE DEFAULT-FIRST ORDER of ledger.MODEL_VERSIONS: the gear
 *  renders these in sequence and the tier's own default has to be the one at
 *  the head, or the menu reads as though the node is pinned to the older
 *  version it is merely listing. */
export const MODEL_VERSIONS: Record<string, string[]> =
  { haiku: ['5.5', '4.5'], opus: ['5.6', '5.5', '5', '4.8'], sonnet: ['5.6', '5.5', '5'], fable: ['5.2', '5.1', '5'],
    mythos: ['5.2', '5.1', '5'],
    flash: ['3.8', '3.7', '3.6'], astra: ['6.3', '6.2', '6'], sol: ['6.2', '6.1', '6', '5.6'], terra: ['6.1', '5.6'], luna: ['6', '5.6'],
    spark: ['1.3', '1.2'] }
/** The codex family (FR-15 preview) — ChatGPT/OpenAI tiers. A
 *  SEPARATE list, never merged into TIERS: every existing surface iterates
 *  TIERS, and a family that cannot be hired yet must not grow chips there by
 *  accident. Mirrors backend providers.py (CODEX_TIERS / CODEX_MODELS) the
 *  same way TIER_SEAT mirrors ledger.TIERS. User ruling 2026-09-22 sets
 *  Sol to 2 and Luna to 0.1 credits, across supported model versions.
 *  GPT-6.1 Terra (2026-10-26) seats Terra at 1 by the input-price rule;
 *  GPT-6.2 Astra (2026-11-17) seats Astra at 8 the same way ($8 input).
 *  The legacy reserve tier stays 0.2; fractions remain real seat costs.
 *  The hire surfaces use this family list when the Codex CLI is
 *  available. Astra joined it on 2026-09-24 (user: "can you make astra a
 *  given? not only conditionally present") — it no longer waits for the
 *  account's live model list. Mirrors providers._CODEX_ALWAYS_TIER_NAMES. */
export const CODEX_ALWAYS_TIERS = ['luna', 'terra', 'sol', 'astra']
/** LEGACY Codex tokens (user ruling 2026-09-04, audit item 12): known to the
 *  axis so a node that already wears one keeps its letter, colour, seat and
 *  provider class — but NEVER offered by any hire or switch surface
 *  (`codexTierOffer` answers 'hide' for them unconditionally). `gpt-reserve`
 *  stopped being a tier: a Luna 5.6 agent may spend OpenAI's reserve pool
 *  first and fall back to the direct lane; GPT-6 Luna runs direct. The backend's route receipt
 *  (`TreeNode.codex_route`) says which one a turn actually ran on. Mirrors
 *  providers.LEGACY_CODEX_TIERS. */
export const LEGACY_CODEX_TIERS = ['gpt-reserve']
/** OPT-IN LEGACY tiers (user 2026-09-30: "keep it as a legacy option but
 *  remove it by default"). Still real, hireable tiers — the backend accepts
 *  them and a node wearing one keeps its letter, colour and seat — but no
 *  hire or switch surface offers them unless App settings > Providers >
 *  "show legacy models" is on, and then they carry a "legacy" mark. Unlike
 *  LEGACY_CODEX_TIERS, which no surface ever offers. Gemini Pro (the
 *  antigravity `pro` tier) joined on 2026-09-30 (user: "deprecate and disable
 *  gemini pro", then: same "show legacy models" checkbox as Terra). Terra left
 *  on 2026-10-26: GPT-6.1 Terra made it a current tier again (user: "make
 *  sure to take terra out of the legacy models checkbox"). */
/** Gemini 3.8 Flash joined on 2026-11-13 (user md16909f83245 "Now"): Gemini 4 Hydrogen takes its place among
 *  the current tiers, and Flash is offered only with "show legacy models" on. */
// Argon joined on 2026-11-19 (USER me5cc210883ca). Carbon joined permanently on 2026-12-18 (USER m4d51625d1e65 "mark
// carbon as legacy again, fully this time, like argon"), superseding 2026-12-13 m07b40268a72a. Mirrors catalog.rs legacy.
export const OPT_IN_LEGACY_TIERS = ['pro', 'flash', 'argon', 'carbon']
/** A tier that becomes opt-in legacy while its successor is offered (introduced for Argon
 *  under USER 2026-11-17 m32a4af643c1c; Argon moved permanently into OPT_IN_LEGACY_TIERS on
 *  2026-11-19 me5cc210883ca / 2026-12-01 m01c92487688f). Carbon left this table under
 *  USER 2026-12-13 m07b40268a72a ("also stop hiding carbon when neon is available, show both
 *  together"), superseding the 2026-11-19 Carbon-under-Neon rule; since 2026-12-18 (m4d51625d1e65) Carbon is in
 *  OPT_IN_LEGACY_TIERS outright, with no successor condition. Keep the mechanism intact. */
export const SUCCEEDED_LEGACY_TIERS: Record<string, string> = {}
/** All KNOWN Codex tiers — legacy tokens (for the nodes wearing them) and
 *  the always-offered hireable family. A future rollout tier would be listed
 *  here but not in `CODEX_ALWAYS_TIERS`; `codexTierOffer` would then require
 *  it in the backend's live account-scoped tier rows. None exists today. */
export const CODEX_TIERS = [...LEGACY_CODEX_TIERS, ...CODEX_ALWAYS_TIERS]
export const CODEX_TIER_LETTER: Record<string, string> = {
  'gpt-reserve': 'R', luna: 'L', terra: 'T', sol: 'S', astra: 'A' }
export const CODEX_TIER_SEAT: Record<string, number> = {
  'gpt-reserve': 0.2, luna: 0.1, terra: 1, sol: 2, astra: 8 }
/** The antigravity family (D-189, re-walked for the Antigravity CLI
 *  2026-09-02) — Google tiers served by `agy`: flash (3.8-flash, with 3.7 and
 *  3.6 in the version menu) and pro (3.1-pro). Same separate-list rule as the
 *  codex family. Seats by the standing rule: flash $1.50 standing → 1 (the
 *  $0.75 launch price is a promo), pro $2 → 2 (the >200K long-context
 *  surcharge never sets a seat). */
/** Hydrogen (`gemini-4-hydrogen`, user 2026-11-12) stands right after Flash, so it takes Flash's place in the
 *  default order while Flash is hidden as legacy. It is ALWAYS offered, unlike the conditional Gemini 4 tiers
 *  (user 2026-11-13 "make hydrogen always available unconditionally regardless of the check"). Seat 1 by the
 *  input-price rule ($1.5 per million), a placeholder like its letter until a real turn. */
/** Helium (`gemini-helium`, USER 2026-12-18 m95b52e782358) stands right after Hydrogen: a light model in its class at
 *  its seat 1, CONDITIONAL (offered only while agy lists it); Hydrogen is not replaced. Letter E: H is Hydrogen's. */
export const ANTIGRAVITY_TIERS = ['flash', 'hydrogen', 'helium', 'pro', 'argon', 'krypton', 'neon', 'carbon', 'titanium', 'agy-sonnet', 'agy-opus']
export const ANTIGRAVITY_TIER_LETTER: Record<string, string> =
  { flash: 'F', hydrogen: 'H', helium: 'E', pro: 'P', argon: 'A', krypton: 'K', neon: 'N', carbon: 'C', titanium: 'T', 'agy-sonnet': 'S', 'agy-opus': 'O' }
/** Argon and Krypton seats are PLACEHOLDERS copied from pro (coordinator ruling
 *  2026-10-01; Krypton took Barium's row, user 2026-11-11). Carbon costs 4 by the
 *  user's ruling (2026-11-12 "change carbon's credit cost to 4"); it was the same
 *  placeholder 2 before. Mirrors catalog.rs. */
// Neon: speculative (USER 2026-11-18 mcfdf1e158062); seat 3 by the user's ruling 2026-11-25 meb8ff6987262.
// Titanium (USER 2026-12-16 m1a4cebc3624c): Carbon's seat 4, an estimate (no public price); 'T' shares Terra's letter.
export const ANTIGRAVITY_TIER_SEAT: Record<string, number> =
  { flash: 1, hydrogen: 1, helium: 1, pro: 2, argon: 2, krypton: 2, neon: 3, carbon: 4, titanium: 4, 'agy-sonnet': 2, 'agy-opus': 4 }
/** CONDITIONAL antigravity tiers — Gemini 4 Argon (`gemini-4-argon`, user
 *  2026-10-01), Krypton (`gemini-4-krypton`, user 2026-11-11, in Barium's place) and
 *  Neon (`gemini-4-neon`, speculative USER 2026-11-18 mcfdf1e158062) and
 *  Carbon (`gemini-4-carbon`, user 2026-10-10, confirmed 2026-11-11). Known to the
 *  axis (a node wearing one keeps its letter,
 *  colour and seat) but offered by NO chooser until the backend's providers
 *  payload lists it among the Antigravity tier rows, which it does only while
 *  the account's live `agy models` list contains that id. Mirrors
 *  providers.CONDITIONAL_ANTIGRAVITY_TIERS. */
// The Claude tiers depend on the Runtime opt-in. They have no version picker.
export const CONDITIONAL_ANTIGRAVITY_TIERS = ['argon', 'krypton', 'neon', 'carbon', 'titanium', 'helium', 'agy-sonnet', 'agy-opus']
/** The Muse Code family (2026-10-12) — Muse Wonder, Muse Wonder Full and
 *  Muse Spark (1.3, with 1.2 in the version menu). EVERY ONE IS CONDITIONAL:
 *  offered only while the providers payload's Muse tier rows list it, which
 *  the backend does only while the signed-in account's own Muse catalog
 *  lists the tier's model (a bundled catalog row never counts; user
 *  2026-10-12). Seats approved by the user 2026-10-12: wonder 4, wonder-full
 *  10, spark 2. Mirrors catalog.rs. */
export const MUSE_TIERS = ['wonder', 'wonder-full', 'spark']
export const MUSE_TIER_LETTER: Record<string, string> = { wonder: 'W', 'wonder-full': 'F', spark: 'S' }
export const MUSE_TIER_SEAT: Record<string, number> = { wonder: 4, 'wonder-full': 10, spark: 2 }
/** THE ONE LISTING RULE (user 2026-10-13): wherever the tiers of a provider
 *  are listed together — hire sheet and chips, switch-model menu, context
 *  menus, the rehire list, the header inventory — the dearest seat comes
 *  first, and equal seats keep the order they were given. Mirrors the
 *  engine's `catalog::listed`, so a tier added to a family orders itself.
 *  Antigravity keeps Claude-backed tiers first, then Gemini tiers, and sorts
 *  by seat within each group through `orderAntigravityTiers`.
 *
 *  ⚠ THE DECLARATION ORDER OF `TIERS`, `CODEX_TIERS`, … IS NOT A DISPLAY
 *  ORDER. It is the order a DEFAULT is taken from (the hire sheet and Quick
 *  chat open on the first tier offered), and changing it would change what
 *  they open on. Lists read the `*_LISTED` arrays below; defaults keep
 *  reading the family arrays. */
export const bySeatDesc = (tiers: readonly string[], seatOf: (tier: string) => number): string[] =>
  tiers.map((tier, at) => ({ tier, at, seat: Number.isFinite(seatOf(tier)) ? seatOf(tier) : 0 }))
    .sort((a, b) => b.seat - a.seat || a.at - b.at)
    .map((e) => e.tier)
/** Antigravity tier lists group Claude-backed tiers before Gemini tiers.
 *  Keep that group order shared across surfaces; each surface supplies
 *  its own seat direction, and equal seats retain their incoming order. */
const DEFAULT_ANTIGRAVITY_GROUP_ORDER = ['claude', 'gemini']
let catalogProviderGroups: Record<string, string[]> = { google: [...DEFAULT_ANTIGRAVITY_GROUP_ORDER] }
const catalogGroups: Record<string, string> = {
  flash: 'gemini', hydrogen: 'gemini', helium: 'gemini', pro: 'gemini',
  argon: 'gemini', krypton: 'gemini', neon: 'gemini', carbon: 'gemini', titanium: 'gemini',
  'agy-sonnet': 'claude', 'agy-opus': 'claude',
}
const catalogLabels: Record<string, string> = {
  'agy-sonnet': 'sonnet (antigravity)',
  'agy-opus': 'opus (antigravity)',
}
const catalogDisplayFamilies: Record<string, string> = {
  haiku: 'Claude Haiku', sonnet: 'Claude Sonnet', opus: 'Claude Opus', fable: 'Claude Fable', mythos: 'Claude Mythos',
  'gpt-reserve': 'ChatGPT Reserve', luna: 'ChatGPT Luna', terra: 'ChatGPT Terra', sol: 'ChatGPT Sol', astra: 'ChatGPT Astra',
  flash: 'Gemini Flash', hydrogen: 'Gemini Hydrogen', helium: 'Gemini Helium', pro: 'Gemini Pro',
  argon: 'Gemini Argon', krypton: 'Gemini Krypton', neon: 'Gemini Neon', carbon: 'Gemini Carbon', titanium: 'Gemini Titanium',
  'agy-sonnet': 'Claude Sonnet', 'agy-opus': 'Claude Opus',
  wonder: 'Muse Wonder', 'wonder-full': 'Muse Wonder Full', spark: 'Muse Spark',
}
const catalogHardLegacy = new Set<string>(['gpt-reserve'])
const catalogExcludeAutopsy = new Set<string>(['fable', 'mythos'])
const catalogAntigravityClaude = new Set<string>(['agy-sonnet', 'agy-opus'])
const SHIPPED_OPT_IN_ORDER = ['pro', 'flash', 'argon', 'carbon']

const antigravityGroup = (tier: string): string =>
  catalogGroups[tier] ?? (tier.startsWith('agy-') ? 'claude' : 'gemini')
export const orderAntigravityTiers = (
  tiers: readonly string[], seatOf: (tier: string) => number, direction: 'asc' | 'desc',
): string[] => {
  const order = catalogProviderGroups.google?.length ? catalogProviderGroups.google : DEFAULT_ANTIGRAVITY_GROUP_ORDER
  const groupRank = new Map(order.map((group, index) => [group, index]))
  return tiers.map((tier, at) => ({ tier, at,
    group: groupRank.get(antigravityGroup(tier)) ?? order.length,
    seat: Number.isFinite(seatOf(tier)) ? seatOf(tier) : 0,
  })).sort((a, b) => a.group - b.group
    || (direction === 'asc' ? a.seat - b.seat : b.seat - a.seat)
    || a.at - b.at).map(({ tier }) => tier)
}
export const isCatalogAntigravityClaudeTier = (tier: string): boolean =>
  catalogAntigravityClaude.has(tier)
export const optInLegacyDisplayNames = (): string[] => {
  const ordered = [
    ...SHIPPED_OPT_IN_ORDER.filter((t) => OPT_IN_LEGACY_TIERS.includes(t)),
    ...OPT_IN_LEGACY_TIERS.filter((t) => !SHIPPED_OPT_IN_ORDER.includes(t)),
  ]
  return ordered.map((t) => catalogDisplayFamilies[t] || tierLabel(t))
}
export const TIERS_LISTED = bySeatDesc(TIERS, (t) => TIER_SEAT[t] ?? 0)
export const CODEX_TIERS_LISTED = bySeatDesc(CODEX_TIERS, (t) => CODEX_TIER_SEAT[t] ?? 0)
export const ANTIGRAVITY_TIERS_LISTED = orderAntigravityTiers(
  ANTIGRAVITY_TIERS, (t) => ANTIGRAVITY_TIER_SEAT[t] ?? 0, 'desc')
export const MUSE_TIERS_LISTED = bySeatDesc(MUSE_TIERS, (t) => MUSE_TIER_SEAT[t] ?? 0)
/** The canonical listed family order shared by hire choices and provider
 *  inventories. Backend provider ids and hire-family ids are both accepted. */
const listedFamilyTiers: Record<string, readonly string[]> = {
  claude: TIERS_LISTED,
  codex: CODEX_TIERS_LISTED, openai: CODEX_TIERS_LISTED,
  antigravity: ANTIGRAVITY_TIERS_LISTED, google: ANTIGRAVITY_TIERS_LISTED,
  muse: MUSE_TIERS_LISTED,
}
const familyTiers = (provider: string, order: 'listed' | 'default' = 'listed'): readonly string[] | null => {
  if (order === 'listed') return listedFamilyTiers[provider] ?? null
  switch (provider) {
    case 'claude': return TIERS
    case 'codex': case 'openai': return CODEX_TIERS
    case 'antigravity': case 'google': return ANTIGRAVITY_TIERS
    case 'muse': return MUSE_TIERS
    default: return null
  }
}
/** Sort a provider's tier records by its canonical family listing order.
 *  Runtime-defined providers and unknown tiers retain their relative order. */
export const orderProviderTiers = <T extends { tier: string }>(
  provider: string, tiers: readonly T[],
): T[] => {
  const order = familyTiers(provider)
  if (!order) return [...tiers]
  const rank = new Map(order.map((tier, index) => [tier, index]))
  return tiers.map((value, at) => ({ value, at, rank: rank.get(value.tier) }))
    .sort((a, b) => a.rank === undefined
      ? (b.rank === undefined ? a.at - b.at : 1)
      : (b.rank === undefined ? -1 : a.rank - b.rank))
    .map(({ value }) => value)
}
/** Provider-neutral surfaces (for example the live-agent summary) use this;
 * provider-specific controls keep using their family list. In listing order. */
export const ALL_TIERS = [...TIERS_LISTED, ...CODEX_TIERS_LISTED, ...ANTIGRAVITY_TIERS_LISTED, ...MUSE_TIERS_LISTED]

/** Match the backend's Python len(str) character count for user-facing
 * notices. JavaScript String.length counts UTF-16 code units, so it reports
 * two for a non-BMP character while the API reports one. */
export const unicodeLength = (text: string): number => Array.from(text).length
export const formatCount = (count: number): string => count.toLocaleString('en-US')
/** Every STATIC tier's seat in one table — the merge of the three family
 *  tables above, and the frontend's whole answer for "what does a seat cost"
 *  when the payload does not say.
 *
 *  ⚠ IT EXISTS TO KILL A FIFTH COPY. `OrgCanvas` used to spell the same
 *  eleven prices out again as a literal `tree.tiers ?? {…}` fallback, and on
 *  2026-09-04 that copy was found missing `astra` — added to `ledger.TIERS`
 *  in c5049fa and to `CODEX_TIER_SEAT` here, but never to the literal. So on
 *  a payload without `tiers` the UI quoted a price the backend does not
 *  charge, and only one test noticed. Deriving the fallback from the family
 *  tables means a tier added to a family is priced everywhere at once; the
 *  families themselves are still checked against `ledger.TIERS` by
 *  chiptips §8b.
 *
 *  The OpenRouter half is deliberately NOT here: those tiers are minted at
 *  runtime from the payload, so there is no static price to fall back to. */
export const ALL_TIER_SEAT: Record<string, number> =
  { ...TIER_SEAT, ...CODEX_TIER_SEAT, ...ANTIGRAVITY_TIER_SEAT, ...MUSE_TIER_SEAT }

/* ── THE OPENROUTER FAMILY (2026-09-02) — TIERS MINTED AT RUNTIME ─────────
 *
 * Every family above is a static list mirroring a backend constant. The
 * OpenRouter lane has no constant to mirror: its tiers are the user's
 * FAVORITES (App settings → Providers → the model picker), each one
 * `or-<slugified model id>` with a seat, a letter and a canonical color the
 * backend computes and serves in the /api/providers entry. So this family is
 * a REGISTRY that the payload fills, not a list — and the surfaces that read
 * `TIER_LETTER`, `providerOf` and the `t-<tier>` / `tier-<tier>` CSS classes
 * keep working unchanged because:
 *   · `setOpenRouterTiers` writes each favorite's letter INTO `TIER_LETTER`
 *     (the one display alphabet), and
 *   · it injects a <style> element carrying the SAME rule shapes the static
 *     tiers get in styles.css (`.tier.t-x`, `.sq.tier-x`, …), so a card or
 *     chip for a runtime tier is coloured by exactly the selectors a static
 *     tier is — no render site learns a new prop for colour.
 * Membership is the prefix, as on the backend (`openrouter.is_tier`). */
export const OPENROUTER_PREFIX = 'or-'
export const isOpenRouterTier = (tier: string): boolean =>
  tier.startsWith(OPENROUTER_PREFIX)
let orTiers: ProviderTier[] = []
const OR_STYLE_ID = 'orgtree-openrouter-tiers'
const OR_TIER_RE = /^or-[a-z0-9-]+$/
const OR_COLOR_RE = /^#[0-9a-f]{6}$/i
/** the injected stylesheet for the current favorites — the six selector
 *  shapes styles.css writes per static tier, one block per favorite. Ids and
 *  colors are validated before they reach CSS text: the payload is ours, but
 *  a stylesheet built from strings is still a stylesheet built from strings. */
export const openrouterTierCss = (tiers: ProviderTier[]): string => tiers
  .filter((t) => OR_TIER_RE.test(t.tier))
  .map((t) => {
    const c = t.color && OR_COLOR_RE.test(t.color) ? t.color : '#9aa0a6'
    const id = t.tier
    const mix = (pct: number) => `color-mix(in srgb, ${c} ${pct}%, var(--line))`
    if (isDarkTierColor(c)) {
      // A DARK TIER COLOUR (the xAI black, 2026-09-03) cannot be the ink the
      // way every light colour is — black text on the dark UI is a hole —
      // so the same selectors invert: the colour becomes the FILL, the
      // letter reads in the UI's strong ink, and a lifted grey rim keeps
      // the edge off the panel and off the canvas dot grid. The three
      // guarantees a light colour gets for free (text contrast, a border,
      // a lift) are kept, not the literal rules. The node card's top edge
      // and the mini card's wash take the colour itself: black IS the theme
      // there, and both sit on a lighter panel. Where the backend serves an
      // ACCENT beside a dark colour (the brand palette, 2026-09-03: MiniMax's
      // orange-red, Z.AI's cyan) it IS the rim — the fill of a near-black
      // cannot carry identity, so the rim does; the xAI black serves none
      // and keeps the grey. A light colour never draws an accent.
      const rim = t.accent && OR_COLOR_RE.test(t.accent)
        ? t.accent : 'color-mix(in srgb, var(--ink) 40%, var(--line))'
      const fill = `color:var(--ink-strong);background:${c};border-color:${rim}`
      return [
        `.tier.t-${id}{${fill}}`,
        `.hsof button.t-${id}{${fill}}`,
        `.hsof button.t-${id}:hover:not(:disabled){border-color:var(--ink-strong)}`,
        `.chip.agents b.t-${id}{${fill};border:1px solid ${rim};border-radius:3px;padding:0 3px}`,
        `.sq.tier-${id}{border-top-color:${c}}`,
        `.sq.mini.tier-${id}{--mini-tier:${c}}`,
        `.sq.prov-openrouter.desk.tier-${id}{border-top-color:${c}}`,
      ].join('\n')
    }
    return [
      `.tier.t-${id}{color:${c};border-color:${mix(45)}}`,
      `.hsof button.t-${id}{color:${c};border-color:${mix(45)}}`,
      `.chip.agents b.t-${id}{color:${c}}`,
      `.sq.tier-${id}{border-top-color:${mix(55)}}`,
      `.sq.mini.tier-${id}{--mini-tier:${c}}`,
      `.sq.prov-openrouter.desk.tier-${id}{border-top-color:${c}}`,
    ].join('\n')
  }).join('\n')
/** is this tier colour too dark to be INK on the dark UI? WCAG relative
 *  luminance under 0.03 (≈ #323232). The xAI near-blacks (#020202…#161616,
 *  ≤ 0.007) are far below; the chrome's own line (#3c3c3c, ~0.045) and every
 *  hue-bearing tier colour the backend mints (OKLCH L ≥ .56, ≳ 0.2) are
 *  above — so no colour that was ever ink flips to a fill. */
export const isDarkTierColor = (hex: string): boolean => {
  if (!OR_COLOR_RE.test(hex)) return false
  const lin = (i: number) => {
    const c = parseInt(hex.slice(i, i + 2), 16) / 255
    return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4
  }
  return 0.2126 * lin(1) + 0.7152 * lin(3) + 0.0722 * lin(5) < 0.03
}
/** adopt the payload's favorites as the live family. Idempotent and cheap
 *  when nothing changed, so every surface that polls the payload may call it. */
export const setOpenRouterTiers = (tiers: ProviderTier[] | null | undefined): void => {
  const next = (tiers ?? []).filter((t) => OR_TIER_RE.test(t.tier))
  const same = next.length === orTiers.length && next.every((t, i) => {
    const o = orTiers[i]
    return !!o && o.tier === t.tier && o.color === t.color
      && (o.accent ?? null) === (t.accent ?? null)
      && o.letter === t.letter && o.seat === t.seat && o.name === t.name
      && o.label === t.label && o.model === t.model
      && o.tools === t.tools && o.image === t.image && o.reasoning === t.reasoning
  })
  if (same) return
  orTiers = next.map((t) => ({ ...t }))
  for (const t of orTiers) {
    TIER_LETTER[t.tier] = t.letter
    tierModels[t.tier] = t.model
  }
  if (typeof document === 'undefined') return
  let el = document.getElementById(OR_STYLE_ID)
  if (!el) {
    el = document.createElement('style')
    el.id = OR_STYLE_ID
    document.head.appendChild(el)
  }
  el.textContent = openrouterTierCss(orTiers)
}
export const openrouterTiers = (): ProviderTier[] => orTiers
export const openrouterTierIds = (keep?: string | null): string[] => {
  const ids = orTiers.map((t) => t.tier)
  if (keep && isOpenRouterTier(keep) && !ids.includes(keep)) {
    return [...ids, keep]
  }
  return ids
}
export const openrouterTier = (tier: string): ProviderTier | undefined =>
  orTiers.find((t) => t.tier === tier)
/** How a chosen OpenRouter model's price stands for ordering: 0 priced,
 *  1 free, 2 unknown (a price the catalog did not state is never $0). */
export const openrouterPriceClass = (t: ProviderTier): 0 | 1 | 2 => {
  const rate = (v: number | undefined): number | null => (typeof v === 'number' && Number.isFinite(v) && v >= 0 ? v : null)
  const prompt = rate(t.prompt), completion = rate(t.completion)
  if (t.price_unknown?.length || prompt === null || completion === null) return 2
  return prompt === 0 && completion === 0 ? 1 : 0
}
/** The order the chosen OpenRouter models are listed in (user 2026-10-13): the
 *  dearest first by output price, then input price, then name; free models
 *  after the priced ones, unknown prices last. Mirrors the engine's
 *  `openrouter::by_price_desc`; the catalog browser keeps its own sort. */
export const byOpenrouterPriceDesc = (a: ProviderTier, b: ProviderTier): number => {
  const name = (t: ProviderTier) => (t.name ?? t.label ?? t.model ?? '').toLowerCase()
  return openrouterPriceClass(a) - openrouterPriceClass(b)
    || (b.completion ?? 0) - (a.completion ?? 0)
    || (b.prompt ?? 0) - (a.prompt ?? 0)
    || (name(a) < name(b) ? -1 : name(a) > name(b) ? 1 : 0)
}

/* ── THE LANGUAGE MODEL SERVER FAMILY (2026-10-10) — ALSO MINTED AT RUNTIME ──────
 *
 * The user's own model servers (App settings → Providers → Language model server):
 * every model offered on a server is a tier `ls-<server>-<model>` the
 * /api/providers entry `langserver` carries, the same way OpenRouter's
 * favorites are carried — so this family is a registry too, filled by the
 * same polls, and the surfaces that read `TIER_LETTER`, `providerOf` and the
 * `t-<tier>` / `tier-<tier>` classes keep working unchanged. Unlike
 * OpenRouter there is no per-model colour to honour: every language model server
 * chip wears the lane's own colour. Membership is the prefix, as on the
 * backend (`catalog::is_langserver`). */
export const LANGSERVER_PREFIX = 'ls-'
export const isLangServerTier = (tier: string): boolean =>
  tier.startsWith(LANGSERVER_PREFIX)
let lsTiers: ProviderTier[] = []
const LS_STYLE_ID = 'orgtree-langserver-tiers'
const LS_TIER_RE = /^ls-[a-z0-9-]+$/
/** the injected stylesheet: the static tiers' selector shapes, one block per
 *  tier, all in the lane colour (`--prov-langserver`) */
export const langserverTierCss = (tiers: ProviderTier[]): string => tiers
  .filter((t) => LS_TIER_RE.test(t.tier))
  .map((t) => {
    const id = t.tier
    // the tier identity colour, gold in every theme (the lane ACCENT,
    // --prov-langserver, deepens on light surfaces: styles.css)
    const c = 'var(--tier-langserver)'
    const mix = (pct: number) => `color-mix(in srgb, ${c} ${pct}%, var(--line))`
    return [
      `.tier.t-${id}{color:${c};border-color:${mix(45)}}`,
      `.hsof button.t-${id}{color:${c};border-color:${mix(45)}}`,
      `.chip.agents b.t-${id}{color:${c}}`,
      `.sq.tier-${id}{border-top-color:${mix(55)}}`,
      `.sq.mini.tier-${id}{--mini-tier:${c}}`,
      `.sq.prov-langserver.desk.tier-${id}{border-top-color:${c}}`,
    ].join('\n')
  }).join('\n')
/** adopt the payload's language model server tiers as the live family. Idempotent
 *  and cheap when nothing changed, so every surface that polls may call it. */
export const setLangServerTiers = (tiers: ProviderTier[] | null | undefined): void => {
  const next = (tiers ?? []).filter((t) => LS_TIER_RE.test(t.tier))
  const same = next.length === lsTiers.length && next.every((t, i) => {
    const o = lsTiers[i]
    return !!o && o.tier === t.tier && o.letter === t.letter && o.seat === t.seat
      && o.name === t.name && o.label === t.label && o.model === t.model
  })
  if (same) return
  lsTiers = next.map((t) => ({ ...t }))
  for (const t of lsTiers) {
    TIER_LETTER[t.tier] = t.letter
    tierModels[t.tier] = t.model
  }
  if (typeof document === 'undefined') return
  let el = document.getElementById(LS_STYLE_ID)
  if (!el) {
    el = document.createElement('style')
    el.id = LS_STYLE_ID
    document.head.appendChild(el)
  }
  el.textContent = langserverTierCss(lsTiers)
}
/* ── EDITABLE LOCAL MODEL CATALOG HYDRATION ──────────────────────────────
 * Hydrates shipped defaults + optional `<data_root>/model-catalog.json`
 * overlay from `/api/providers`'s `catalog` descriptor, mutating the live
 * family arrays, maps, and injected CSS stylesheet in place while preserving
 * the separate `or-*` (OpenRouter) and `ls-*` (Language model server) dynamic
 * registries and all shipped styles.css rules. */
const CATALOG_STYLE_ID = 'orgtree-catalog-tiers'
const CATALOG_TIER_RE = /^[a-z0-9][a-z0-9-]{0,63}$/
const CATALOG_PROVIDERS = new Set(['claude', 'openai', 'google', 'muse'])
let catalogStatus: CatalogPayload | null = null
let catalogDigest = ''
let catalogRevision = 0
const catalogSubs = new Set<() => void>()

const SHIPPED_SNAPSHOT = {
  TIERS: [...TIERS],
  TIER_SEAT: { ...TIER_SEAT },
  CONDITIONAL_CLAUDE_TIERS: [...CONDITIONAL_CLAUDE_TIERS],
  MODEL_VERSIONS: Object.fromEntries(Object.entries(MODEL_VERSIONS).map(([k, v]) => [k, [...v]])),
  CODEX_ALWAYS_TIERS: [...CODEX_ALWAYS_TIERS],
  LEGACY_CODEX_TIERS: [...LEGACY_CODEX_TIERS],
  OPT_IN_LEGACY_TIERS: [...OPT_IN_LEGACY_TIERS],
  CODEX_TIERS: [...CODEX_TIERS],
  CODEX_TIER_LETTER: { ...CODEX_TIER_LETTER },
  CODEX_TIER_SEAT: { ...CODEX_TIER_SEAT },
  ANTIGRAVITY_TIERS: [...ANTIGRAVITY_TIERS],
  ANTIGRAVITY_TIER_LETTER: { ...ANTIGRAVITY_TIER_LETTER },
  ANTIGRAVITY_TIER_SEAT: { ...ANTIGRAVITY_TIER_SEAT },
  CONDITIONAL_ANTIGRAVITY_TIERS: [...CONDITIONAL_ANTIGRAVITY_TIERS],
  MUSE_TIERS: [...MUSE_TIERS],
  MUSE_TIER_LETTER: { ...MUSE_TIER_LETTER },
  MUSE_TIER_SEAT: { ...MUSE_TIER_SEAT },
  TIER_LETTER: { ...TIER_LETTER },
  catalogGroups: { ...catalogGroups },
  catalogLabels: { ...catalogLabels },
  catalogDisplayFamilies: { ...catalogDisplayFamilies },
  catalogHardLegacy: [...catalogHardLegacy],
  catalogExcludeAutopsy: [...catalogExcludeAutopsy],
  catalogAntigravityClaude: [...catalogAntigravityClaude],
}

const replaceArray = (target: string[], next: readonly string[]): void => {
  target.splice(0, target.length, ...next)
}

const replaceRecord = <T,>(target: Record<string, T>, next: Record<string, T>, keepKey?: (k: string) => boolean): void => {
  for (const k of Object.keys(target)) {
    if (!keepKey?.(k)) delete target[k]
  }
  for (const [k, v] of Object.entries(next)) {
    target[k] = v
  }
}

const rebuildListedAndTotals = (): void => {
  replaceArray(TIERS_LISTED, bySeatDesc(TIERS, (t) => TIER_SEAT[t] ?? 0))
  replaceArray(CODEX_TIERS_LISTED, bySeatDesc(CODEX_TIERS, (t) => CODEX_TIER_SEAT[t] ?? 0))
  replaceArray(ANTIGRAVITY_TIERS_LISTED, orderAntigravityTiers(ANTIGRAVITY_TIERS, (t) => ANTIGRAVITY_TIER_SEAT[t] ?? 0, 'desc'))
  replaceArray(MUSE_TIERS_LISTED, bySeatDesc(MUSE_TIERS, (t) => MUSE_TIER_SEAT[t] ?? 0))
  replaceArray(ALL_TIERS, [...TIERS_LISTED, ...CODEX_TIERS_LISTED, ...ANTIGRAVITY_TIERS_LISTED, ...MUSE_TIERS_LISTED])
  replaceRecord(ALL_TIER_SEAT, { ...TIER_SEAT, ...CODEX_TIER_SEAT, ...ANTIGRAVITY_TIER_SEAT, ...MUSE_TIER_SEAT })
}

const notifyCatalogChange = (): void => {
  catalogRevision++
  for (const fn of [...catalogSubs]) fn()
  for (const fn of [...conditionalSubs]) fn()
  for (const fn of [...showLegacySubs]) fn()
}

export const catalogTierCss = (tiers: readonly CatalogTierEntry[]): string => {
  const vars: string[] = []
  const rules: string[] = []
  for (const t of tiers) {
    if (!CATALOG_TIER_RE.test(t.tier) || isOpenRouterTier(t.tier) || isLangServerTier(t.tier) || t.tier === 'project') continue
    if (!CATALOG_PROVIDERS.has(t.provider)) continue
    const hex = t.color?.hex
    if (!hex || !OR_COLOR_RE.test(hex)) continue
    const id = t.tier
    const backing = t.color.backing && OR_COLOR_RE.test(t.color.backing) ? t.color.backing : null
    const accent = t.color.accent && OR_COLOR_RE.test(t.color.accent) ? t.color.accent : null
    const lightBacking = t.color.light_backing && OR_COLOR_RE.test(t.color.light_backing) ? t.color.light_backing : null
    const lightScope = t.color.light_backing_scope === 'token_and_hire' ? 'token_and_hire' : 'hire'
    vars.push(`--tier-${id}:${hex};`)
    if (backing) vars.push(`--tier-${id}-backing:${backing};`)
    const colorRef = `var(--tier-${id})`
    const mix = (pct: number) => `color-mix(in srgb,${colorRef} ${pct}%,var(--line))`
    const classes = [id, ...(t.css_aliases ?? []).filter((a) => CATALOG_TIER_RE.test(a) && !isOpenRouterTier(a) && !isLangServerTier(a))]
    for (const cls of classes) {
      if (backing) {
        const bgRef = `var(--tier-${id}-backing)`
        rules.push(
          `.tier.t-${cls}{color:${colorRef};background:${bgRef};border-color:${mix(45)}}`,
          `.hsof button.t-${cls}{color:${colorRef};background:${bgRef};border-color:${mix(45)}}`,
          `.hsof button.t-${cls}:hover:not(:disabled){border-color:${colorRef}}`,
          `:root:is(.contrast-light,.contrast-solarized-light) :is(.tier.t-${cls},.hsof button.t-${cls}){color:${colorRef};background:${bgRef}}`,
          `.chip.agents b.t-${cls}{color:${colorRef};background:${bgRef};border-radius:2px;padding:0 2px}`,
          `.sq.tier-${cls}{--tier-accent:${colorRef};border-top-color:${mix(55)}}`,
          `.sq.mini.tier-${cls}{--mini-tier:${colorRef}}`,
          `.sq.prov-${t.provider}.desk.tier-${cls}{border-top-color:${colorRef}}`,
        )
      } else if (isDarkTierColor(hex)) {
        const rim = accent ?? 'color-mix(in srgb,var(--ink) 40%,var(--line))'
        const fill = `color:var(--ink-strong);background:${colorRef};border-color:${rim}`
        rules.push(
          `.tier.t-${cls}{${fill}}`,
          `.hsof button.t-${cls}{${fill}}`,
          `.hsof button.t-${cls}:hover:not(:disabled){border-color:var(--ink-strong)}`,
          `.chip.agents b.t-${cls}{${fill};border:1px solid ${rim};border-radius:3px;padding:0 3px}`,
          `.sq.tier-${cls}{--tier-accent:${colorRef};border-top-color:${colorRef}}`,
          `.sq.mini.tier-${cls}{--mini-tier:${colorRef}}`,
          `.sq.prov-${t.provider}.desk.tier-${cls}{border-top-color:${colorRef}}`,
        )
      } else {
        rules.push(
          `.tier.t-${cls}{color:${colorRef};border-color:${mix(45)}}`,
          `.hsof button.t-${cls}{color:${colorRef};border-color:${mix(45)}}`,
          `.chip.agents b.t-${cls}{color:${colorRef}}`,
          `.sq.tier-${cls}{--tier-accent:${colorRef};border-top-color:${mix(55)}}`,
          `.sq.mini.tier-${cls}{--mini-tier:${colorRef}}`,
          `.sq.prov-${t.provider}.desk.tier-${cls}{border-top-color:${colorRef}}`,
        )
        if (lightBacking) {
          if (lightScope === 'token_and_hire') {
            rules.push(`:root:is(.contrast-light,.contrast-solarized-light) :is(.tier.t-${cls},.hsof button.t-${cls}){color:${colorRef};background:${lightBacking}}`)
          } else {
            rules.push(`:root:is(.contrast-light,.contrast-solarized-light) .hsof button.t-${cls}{color:${colorRef};background:${lightBacking}}`)
          }
        }
      }
    }
  }
  if (!vars.length && !rules.length) return ''
  return `:root{${vars.join('')}}\n${rules.join('\n')}`
}

export const getCatalogStatus = (): CatalogPayload | null => catalogStatus
const subscribeCatalog = (fn: () => void): (() => void) => {
  catalogSubs.add(fn)
  return () => { catalogSubs.delete(fn) }
}
export const useCatalogStatus = (): CatalogPayload | null =>
  useSyncExternalStore(subscribeCatalog, getCatalogStatus)

export const setCatalogTiers = (catalog: CatalogPayload | null | undefined): void => {
  if (!catalog) return
  const digest = JSON.stringify(catalog)
  if (digest === catalogDigest) return
  catalogDigest = digest
  catalogStatus = catalog

  const tiers = Array.isArray(catalog.tiers)
    ? catalog.tiers.filter((t) => CATALOG_TIER_RE.test(t.tier) && CATALOG_PROVIDERS.has(t.provider)
      && !isOpenRouterTier(t.tier) && !isLangServerTier(t.tier) && t.tier !== 'project')
    : []
  if (!tiers.length) {
    notifyCatalogChange()
    return
  }

  const byDefaultOrder = (prov: string): CatalogTierEntry[] => tiers
    .map((entry, idx) => ({ entry, idx }))
    .filter(({ entry }) => entry.provider === prov)
    .sort((a, b) => (a.entry.default_order ?? 100) - (b.entry.default_order ?? 100) || a.idx - b.idx)
    .map(({ entry }) => entry)

  const claude = byDefaultOrder('claude')
  const openai = byDefaultOrder('openai')
  const google = byDefaultOrder('google')
  const muse = byDefaultOrder('muse')

  catalogProviderGroups = {
    google: catalog.provider_groups?.google?.length ? [...catalog.provider_groups.google] : [...DEFAULT_ANTIGRAVITY_GROUP_ORDER],
    ...(catalog.provider_groups ?? {}),
  }

  replaceArray(TIERS, claude.map((t) => t.tier))
  replaceRecord(TIER_SEAT, Object.fromEntries(claude.map((t) => [t.tier, t.seat])))
  replaceArray(CONDITIONAL_CLAUDE_TIERS, claude.filter((t) => t.conditional).map((t) => t.tier))

  replaceArray(LEGACY_CODEX_TIERS, openai.filter((t) => t.effective_legacy === 'hard').map((t) => t.tier))
  replaceArray(CODEX_ALWAYS_TIERS, openai.filter((t) => t.effective_legacy !== 'hard' && !t.conditional).map((t) => t.tier))
  replaceArray(CODEX_TIERS, openai.map((t) => t.tier))
  replaceRecord(CODEX_TIER_LETTER, Object.fromEntries(openai.map((t) => [t.tier, t.letter])))
  replaceRecord(CODEX_TIER_SEAT, Object.fromEntries(openai.map((t) => [t.tier, t.seat])))

  replaceArray(ANTIGRAVITY_TIERS, google.map((t) => t.tier))
  replaceRecord(ANTIGRAVITY_TIER_LETTER, Object.fromEntries(google.map((t) => [t.tier, t.letter])))
  replaceRecord(ANTIGRAVITY_TIER_SEAT, Object.fromEntries(google.map((t) => [t.tier, t.seat])))
  const condAgyRaw = google.filter((t) => t.conditional || Boolean(t.setting_gated)).map((t) => t.tier)
  replaceArray(CONDITIONAL_ANTIGRAVITY_TIERS, [
    ...SHIPPED_SNAPSHOT.CONDITIONAL_ANTIGRAVITY_TIERS.filter((t) => condAgyRaw.includes(t)),
    ...condAgyRaw.filter((t) => !SHIPPED_SNAPSHOT.CONDITIONAL_ANTIGRAVITY_TIERS.includes(t)),
  ])

  replaceArray(MUSE_TIERS, muse.map((t) => t.tier))
  replaceRecord(MUSE_TIER_LETTER, Object.fromEntries(muse.map((t) => [t.tier, t.letter])))
  replaceRecord(MUSE_TIER_SEAT, Object.fromEntries(muse.map((t) => [t.tier, t.seat])))

  const optInRaw = tiers.filter((t) => t.effective_legacy === 'opt_in').map((t) => t.tier)
  replaceArray(OPT_IN_LEGACY_TIERS, [
    ...SHIPPED_OPT_IN_ORDER.filter((t) => optInRaw.includes(t)),
    ...optInRaw.filter((t) => !SHIPPED_OPT_IN_ORDER.includes(t)),
  ])

  const nextLetters: Record<string, string> = { project: '▣' }
  const nextVersions: Record<string, string[]> = {}
  const nextGroups: Record<string, string> = {}
  const nextLabels: Record<string, string> = {}
  const nextFamilies: Record<string, string> = {}
  catalogHardLegacy.clear()
  catalogExcludeAutopsy.clear()
  catalogAntigravityClaude.clear()

  for (const t of tiers) {
    nextLetters[t.tier] = t.letter
    if (t.allow_version_pin !== false && Array.isArray(t.versions) && t.versions.length > 1) {
      nextVersions[t.tier] = [...t.versions]
    }
    if (t.group) nextGroups[t.tier] = t.group
    if (t.label) nextLabels[t.tier] = t.label
    if (t.display_family) nextFamilies[t.tier] = t.display_family
    if (t.effective_legacy === 'hard') catalogHardLegacy.add(t.tier)
    if (t.exclude_from_autopsy) catalogExcludeAutopsy.add(t.tier)
    if (t.provider === 'google' && (t.group === 'claude' || t.setting_gated)) {
      catalogAntigravityClaude.add(t.tier)
    }
  }

  replaceRecord(TIER_LETTER, nextLetters, (k) => k === 'project' || isOpenRouterTier(k) || isLangServerTier(k))
  replaceRecord(MODEL_VERSIONS, nextVersions)
  replaceRecord(catalogGroups, nextGroups)
  replaceRecord(catalogLabels, nextLabels)
  replaceRecord(catalogDisplayFamilies, nextFamilies)

  rebuildListedAndTotals()

  if (typeof document !== 'undefined') {
    let el = document.getElementById(CATALOG_STYLE_ID)
    if (!el) {
      el = document.createElement('style')
      el.id = CATALOG_STYLE_ID
      document.head.appendChild(el)
    }
    el.textContent = catalogTierCss(tiers)
  }

  notifyCatalogChange()
}

export const resetCatalogToShipped = (): void => {
  catalogStatus = null
  catalogDigest = ''
  catalogProviderGroups = { google: [...DEFAULT_ANTIGRAVITY_GROUP_ORDER] }
  replaceArray(TIERS, SHIPPED_SNAPSHOT.TIERS)
  replaceRecord(TIER_SEAT, SHIPPED_SNAPSHOT.TIER_SEAT)
  replaceArray(CONDITIONAL_CLAUDE_TIERS, SHIPPED_SNAPSHOT.CONDITIONAL_CLAUDE_TIERS)
  replaceRecord(
    MODEL_VERSIONS,
    Object.fromEntries(Object.entries(SHIPPED_SNAPSHOT.MODEL_VERSIONS).map(([k, v]) => [k, [...v]])),
  )
  replaceArray(CODEX_ALWAYS_TIERS, SHIPPED_SNAPSHOT.CODEX_ALWAYS_TIERS)
  replaceArray(LEGACY_CODEX_TIERS, SHIPPED_SNAPSHOT.LEGACY_CODEX_TIERS)
  replaceArray(OPT_IN_LEGACY_TIERS, SHIPPED_SNAPSHOT.OPT_IN_LEGACY_TIERS)
  replaceArray(CODEX_TIERS, SHIPPED_SNAPSHOT.CODEX_TIERS)
  replaceRecord(CODEX_TIER_LETTER, SHIPPED_SNAPSHOT.CODEX_TIER_LETTER)
  replaceRecord(CODEX_TIER_SEAT, SHIPPED_SNAPSHOT.CODEX_TIER_SEAT)
  replaceArray(ANTIGRAVITY_TIERS, SHIPPED_SNAPSHOT.ANTIGRAVITY_TIERS)
  replaceRecord(ANTIGRAVITY_TIER_LETTER, SHIPPED_SNAPSHOT.ANTIGRAVITY_TIER_LETTER)
  replaceRecord(ANTIGRAVITY_TIER_SEAT, SHIPPED_SNAPSHOT.ANTIGRAVITY_TIER_SEAT)
  replaceArray(CONDITIONAL_ANTIGRAVITY_TIERS, SHIPPED_SNAPSHOT.CONDITIONAL_ANTIGRAVITY_TIERS)
  replaceArray(MUSE_TIERS, SHIPPED_SNAPSHOT.MUSE_TIERS)
  replaceRecord(MUSE_TIER_LETTER, SHIPPED_SNAPSHOT.MUSE_TIER_LETTER)
  replaceRecord(MUSE_TIER_SEAT, SHIPPED_SNAPSHOT.MUSE_TIER_SEAT)
  replaceRecord(TIER_LETTER, SHIPPED_SNAPSHOT.TIER_LETTER, (k) => k === 'project' || isOpenRouterTier(k) || isLangServerTier(k))
  replaceRecord(catalogGroups, SHIPPED_SNAPSHOT.catalogGroups)
  replaceRecord(catalogLabels, SHIPPED_SNAPSHOT.catalogLabels)
  replaceRecord(catalogDisplayFamilies, SHIPPED_SNAPSHOT.catalogDisplayFamilies)
  catalogHardLegacy.clear()
  for (const t of SHIPPED_SNAPSHOT.catalogHardLegacy) catalogHardLegacy.add(t)
  catalogExcludeAutopsy.clear()
  for (const t of SHIPPED_SNAPSHOT.catalogExcludeAutopsy) catalogExcludeAutopsy.add(t)
  catalogAntigravityClaude.clear()
  for (const t of SHIPPED_SNAPSHOT.catalogAntigravityClaude) catalogAntigravityClaude.add(t)
  rebuildListedAndTotals()
  if (typeof document !== 'undefined') {
    document.getElementById(CATALOG_STYLE_ID)?.remove()
  }
  notifyCatalogChange()
}

/** Hydrate the editable model catalog and both runtime tier registries from
 *  one providers payload. The app feed calls this before any consumer
 *  re-renders (appfeed.ts `onAppValue`), so every tier picker sees custom
 *  tiers, new model versions, and live conditional legacy changes in the same
 *  render as the payload that carries them. */
export const syncProviderRegistries = (payload: unknown): void => {
  const p = payload as { catalog?: CatalogPayload; providers?: { id?: string; tiers?: ProviderTier[] }[] } | null
  if (p?.catalog) setCatalogTiers(p.catalog)
  const providers = p?.providers
  if (!Array.isArray(providers)) return
  syncFastModes(providers)
  setOpenRouterTiers(providers.find((x) => x.id === 'openrouter')?.tiers)
  setLangServerTiers(providers.find((x) => x.id === 'langserver')?.tiers)
}
export const langserverTiers = (): ProviderTier[] => lsTiers
export const langserverTierIds = (keep?: string | null): string[] => {
  const ids = lsTiers.map((t) => t.tier)
  if (keep && isLangServerTier(keep) && !ids.includes(keep)) {
    return [...ids, keep]
  }
  return ids
}
export const langserverTier = (tier: string): ProviderTier | undefined =>
  lsTiers.find((t) => t.tier === tier)

/* ── WHAT THE USER READS FOR A TIER (2026-09-03) ──────────────────────────
 * User ask, verbatim: "remove the or- and provider name prefix from openrouter
 * model names". An OpenRouter tier is `or-anthropic-claude-sonnet-5` in every
 * key, class name and request — and `claude-sonnet-5` in every place a person
 * reads it. `tierLabel` is the ONE door: every surface that prints a tier
 * name goes through it, so a static tier still prints itself (`sonnet`) and
 * an OpenRouter tier prints its model's label. */
/** the model id after its vendor namespace — `anthropic/claude-sonnet-5` →
 *  `claude-sonnet-5`, the `:free` variant suffix KEPT (a different model at
 *  a different price; the live catalog has 74 such pairs). Mirrors backend
 *  `openrouter.model_label`; where the payload carries a `label` that wins,
 *  because the backend is the one that sees when two favorites would read
 *  the same and keeps both at their full ids. */
export const modelLabel = (modelId: string): string =>
  modelId.includes('/') ? modelId.slice(modelId.indexOf('/') + 1) : modelId
/** tier → model id, remembered from every providers payload and tree payload
 *  seen. A node still running on a favorite that was since DESELECTED has no
 *  registry row; the org doc's own add-only `models` table is where its name
 *  comes from, and a tier once seen is never forgotten within the session. */
const tierModels: Record<string, string> = {}
export const noteTierModels = (
  models: Record<string, string> | null | undefined): void => {
  for (const [tier, model] of Object.entries(models ?? {})) {
    if ((OR_TIER_RE.test(tier) || LS_TIER_RE.test(tier)) && typeof model === 'string' && model) {
      tierModels[tier] = model
    }
  }
}
/** what the user reads for ANY tier: a static tier is its own name; an
 *  OpenRouter tier is its model's label — from the registry, else from the
 *  remembered tier→model table, else (a tier nothing has ever described)
 *  the slug without its `or-` prefix. */
export const tierLabel = (tier: string): string => {
  if (catalogLabels[tier]) return catalogLabels[tier]
  if (isLangServerTier(tier)) {
    const l = langserverTier(tier)
    if (l) return l.name ?? l.label ?? l.model
    return tierModels[tier] ?? tier.slice(LANGSERVER_PREFIX.length)
  }
  if (!isOpenRouterTier(tier)) return tier
  const t = openrouterTier(tier)
  if (t) return t.label ?? modelLabel(t.model)
  const m = tierModels[tier]
  return m ? modelLabel(m) : tier.slice(OPENROUTER_PREFIX.length)
}
/* ── THE TOOL DECLARATION, IN ONE VOICE ───────────────────────────────────
 * The OpenRouter catalog says whether a model declares tool support, and
 * until 2026-09-05 that reached the picker and stopped there: the favorites
 * strip, the hire sheet and both switch selects never carried it, so every
 * decision after the first was made without it.
 *
 * ⚠ ONE FORMATTER, because four surfaces print this and four surfaces that
 * each wrote their own phrase would come to disagree — the `tierLabel`
 * lesson one screen up. Every caller renders this string verbatim.
 *
 * ⚠ THREE STATES, AND `(catalog)` ON ALL THREE. `undefined`/`null` is
 * "the catalog declared nothing readable", which is NOT "declared no
 * support" — the picker's old `!m.tools` test collapsed them and printed a
 * capability gap the catalog never claimed. And the suffix is on every
 * state, not just the unknown one, because the SOURCE is the same in all
 * three: this is what openrouter.ai's catalog declares about the model. It
 * is not an observation. Nothing here has run a turn, a tool call or a
 * refusal against the model, so no wording may imply that it has. */
export const toolsNote = (tools: boolean | null | undefined): string =>
  capabilityNote('tools', tools)
/* ── UNIT C (2026-09-05): two more declarations, the SAME voice ──────────
 * `image` is the catalog's `architecture.input_modalities` naming image;
 * `reasoning` is whether its `supported_parameters` names the `reasoning`
 * REQUEST PARAMETER. The second is deliberately worded "Reasoning parameter":
 * membership in a parameter list is not a claim about how a model thinks,
 * and the label must not assert more than the list does.
 *
 * ⚠ DISCLOSURE, NOT BEHAVIOUR. Orgtree sends image content blocks and
 * `--effort` to every OpenRouter seat regardless of these values. None of
 * these strings may read as "images work", "images will be refused",
 * "thinking is on" or "effort is honoured" — no turn is behind any of them.
 *
 * `toolsNote` keeps meaning TOOLS ONLY. Callsites that want all three move
 * to `tierCapabilityNotes` / `capabilityNotes` on purpose, so a reader of a
 * tools-only phrase is never handed three. */
export type CapabilityKind = 'tools' | 'image' | 'reasoning'
const CAPABILITY_LABEL: Record<CapabilityKind, string> = {
  tools: 'Tools', image: 'Image input', reasoning: 'Reasoning parameter',
}
export const capabilityNote = (kind: CapabilityKind,
  value: boolean | null | undefined): string =>
  value === true ? `${CAPABILITY_LABEL[kind]}: supported (catalog)`
    : value === false ? `${CAPABILITY_LABEL[kind]}: not supported (catalog)`
      : `${CAPABILITY_LABEL[kind]}: unknown (catalog)`
/** all three notes for one catalog row / tier row, in a fixed order, joined
 *  by ` · `. An absent field (older backend) is unknown, never skipped: a
 *  skipped note would render the same blank as a lane that has no catalog. */
export const capabilityNotes = (c: { tools?: boolean | null,
  image?: boolean | null, reasoning?: boolean | null } | null | undefined): string =>
  (['tools', 'image', 'reasoning'] as const)
    .map((k) => capabilityNote(k, c ? c[k] : null)).join(' · ')
/** the tools note for a TIER. '' for a static Claude/Codex/Antigravity tier —
 *  the catalog is an OpenRouter fact and inventing one for another lane would
 *  be a claim no catalog made.
 *
 *  ⚠ AN OPENROUTER TIER THE REGISTRY DOES NOT CARRY IS `unknown`, NOT SILENT.
 *  The registry holds the current favorites, so a tier missing from it has no
 *  catalog metadata available at all — which is precisely what unknown means.
 *  Returning '' would render the same blank as a fully-supported Claude tier.
 *  This is a rule about the FORMATTER's answer and claims nothing about which
 *  surfaces can reach it. */
export const tierToolsNote = (tier: string): string => {
  if (!isOpenRouterTier(tier)) return ''
  const t = openrouterTier(tier)
  return toolsNote(t ? t.tools : null)
}
/** Model choice tooltips show only known catalog declarations. Unknown
 * values do not add information to a picker (user 2026-10-07). */
export const tierCapabilityNotes = (tier: string): string => {
  if (!isOpenRouterTier(tier)) return ''
  const row = openrouterTier(tier)
  return (['tools', 'image', 'reasoning'] as const)
    .filter(k => typeof row?.[k] === 'boolean')
    .map(k => capabilityNote(k, row![k])).join(' · ')
}
export const modelChoiceLabel = (tier: string, seat: number, reason?: string | null): string =>
  `${tierLabel(tier)} · seat ${fmtCredits(seat)}${reason ? ` — ${reason}` : ''}`
export const modelChoiceTitle = (tier: string, reason?: string | null): string | undefined =>
  [reason, legacyMark(tier).trim(), tierCapabilityNotes(tier)].filter(Boolean).join(' · ') || undefined
/** seat for ANY tier the static tables or the registry know */
export const anyTierSeat = (tier: string): number =>
  TIER_SEAT[tier] ?? CODEX_TIER_SEAT[tier] ?? ANTIGRAVITY_TIER_SEAT[tier] ?? MUSE_TIER_SEAT[tier]
    ?? openrouterTier(tier)?.seat ?? langserverTier(tier)?.seat ?? 0

/** Which PROVIDER a tier runs on — the UI mirror of backend
 *  `providers.provider_of` (D-196). Derived from the family lists ABOVE
 *  rather than a fresh table, so a tier added to one of them is classified
 *  correctly here without a second edit.
 *
 *  Every caller that needs "do these two tiers live on the same provider"
 *  must use this instead of testing membership inline — D-182's lesson, which
 *  cost a live bug: three copies of one question existed, two agreed, and the
 *  odd one out shipped. Unknown tiers answer 'claude', matching the backend:
 *  the answer decides whether a change CROSSES providers, and wrongly
 *  claiming a crossing would offer to destroy a conversation that was never
 *  at risk. The OpenRouter answer is by PREFIX, as on the backend: a favorite
 *  the registry has not seen yet is still an OpenRouter tier. */
export type ProviderId = 'openai' | 'google' | 'claude' | 'openrouter' | 'langserver' | 'muse'
export const providerOf = (tier: string): ProviderId =>
  (CODEX_TIERS.includes(tier) ? 'openai'
    : ANTIGRAVITY_TIERS.includes(tier) ? 'google'
    : MUSE_TIERS.includes(tier) ? 'muse'
      : isOpenRouterTier(tier) ? 'openrouter'
        : isLangServerTier(tier) ? 'langserver' : 'claude')

/** D-201 halo class for a live agent card or desk (user ruling 2026-09-28):
 *  the halo means a CLI process EXISTS for this seat, parked or serving a
 *  turn (proc_live). It used to follow proc_warm ("parked and ready"), which
 *  is cleared the moment the process is claimed for a turn, so the halo went
 *  dark exactly while the process was working. '' for a non-live node. */
export const procHaloClass = (node: { state: string; proc_live?: boolean }): string =>
  node.state !== 'live' ? '' : node.proc_live ? 'proc-warm' : 'proc-cold'

/** How a provider is named to the user in prose. The dialog says "Codex",
 *  not "openai" — the user picks tiers by the product name they see on the
 *  chips and in the accounts panel. */
export const PROVIDER_LABEL: Record<string, string> = {
  openai: 'Codex', google: 'Antigravity', claude: 'Claude', openrouter: 'OpenRouter',
  muse: 'Muse',
  langserver: 'Language model servers' }

/** Muse's provider color — the value styles.css `--prov-muse` holds too
 *  (keep the two equal; tests/musecolor.test.tsx compares them): the pale
 *  cyan sampled from Muse Code's official landing art
 *  (dev.meta.ai/images/landing/model_api_muse_glimmer.png, pixel 1210,246;
 *  lead decision 2026-10-13 on the user's "exact baby-blue cyan from official
 *  Muse marketing"). Too pale for text on the light surfaces (1.36:1 on
 *  white): there the stylesheet rebinds `--prov-muse` to the same hue at
 *  34.6 % lightness, #0077b0 (4.56:1 or more on every light surface). */
export const MUSE_COLOR: string = THEME_ACCENTS.muse

/** One provider's hire state as a hire surface needs it — the `/api/providers`
 *  entry narrowed to the three things any surface asks. `null`/`undefined`
 *  means the payload has not arrived yet, which is NOT the same as absent. */
export interface HireState {
  enabled: boolean
  installed: boolean
  reason: string | null
  signedOut?: boolean
  previewTiers?: string[]
  /** D-203's seam, agreed with `settings-menu` and built here so their change
   *  is a server field rather than a frontend refactor: the user has switched
   *  this provider OFF in settings. Distinct from `installed` ON PURPOSE —
   *  "absent" and "deliberately disabled" must stay tellable apart, because
   *  Claude reports the first on the accounts page and should not nag about
   *  installing something that is sitting right there. MISSING MEANS ON: an
   *  old backend, or one that has never heard of the setting, must not read
   *  as every provider disabled. */
  userEnabled?: boolean
  /** At least one engine-listed account is enabled for the current org.
   * Unknown is not false; keep machine discovery/sign-in behavior while loading. */
  orgEnabled?: boolean
  /** The reserve POOL (item 12) — what a `luna` hire spends first. Rendered
   *  for disclosure only (the accounts panel); it decides no offer. Absent
   *  on an older backend. */
  reserve?: ReserveInfo | null
  /** Tier ids this provider actually offered in its latest payload. Used only
   *  to tighten known conditional rollout tiers; stable tiers retain the
   *  family-level compatibility behavior when talking to an older backend. */
  offeredTiers?: string[]
}

/** What a hire surface should DO with one provider's tier family (D-199).
 *
 *  'offer'   — render live hire buttons.
 *  'disable' — render them, disabled, with `reason` as the tooltip.
 *  'hide'    — do not render the family at all.
 *
 *  ⚠ THE ONE IMPLEMENTATION. Every hire surface calls this — the node chips,
 *  the eye chips, the mobile sheet, and anything wrapping them (the far-zoom
 *  compact control takes its list from whatever this produced, and must not
 *  re-derive it). Before D-199 each surface decided for itself and they
 *  disagreed: an unavailable family was a disabled preview on the subordinate
 *  strip, HIDDEN on the side and top strips, and always shown in the mobile
 *  sheet — the same provider visible on one edge of a card and absent from
 *  another. Claude was not asked at all and so was always offered.
 *
 *  THE SPLIT (user 2026-08-30, "i want them to only see the hire buttons for
 *  the agent harnesses they actually have set up"; ruled by coordinator):
 *  NOT INSTALLED HIDES, SIGNED-OUT DISABLES. They are different claims. "You
 *  have not installed Codex" is a fact about the MACHINE — identical on every
 *  card, and repeating it on thirty hovers is noise, not discoverability; the
 *  accounts panel is its home and carries the install command. "Installed but
 *  signed out" is about a harness the user demonstrably HAS, where a silent
 *  gap reads as the app losing it and the remedy is one command away — so it
 *  stays visible, carrying its own reason.
 *
 *  ⚠ UNKNOWN MEANS OFFER, AND THE FIRST DRAFT OF THIS HAD IT WRONG. Hiding and
 *  disabling both require POSITIVE knowledge; until the payload arrives we
 *  behave exactly as this app always did, and the SERVER gate added in the
 *  same change is what makes that safe — a click on something unavailable is
 *  refused at the door with the same reason the chip would have carried.
 *
 *  The tempting reading is the cautious one, "unknown → disable". It is worse
 *  in both directions. The payload is not always fast (a cold codex probe can
 *  shell out to `--version`), so the common case becomes a dead hire control
 *  on a perfectly good machine for as long as that takes. And `getProviders`
 *  swallows its own failure — a fetch that never resolves leaves the state
 *  null FOREVER, so "disable" is not a brief flicker but a permanently
 *  unusable hire strip, while "offer" degrades to precisely today's
 *  behaviour. A transient detection problem must not be able to brick hiring;
 *  that is the same fear the old Claude exemption was written out of, and it
 *  was right about the danger even though it was wrong about the remedy. */
export type FamilyOffer = 'offer' | 'disable' | 'hide'

export const familyOffer = (h: HireState | null | undefined): FamilyOffer =>
  (h == null ? 'offer'
    // A provider switched off in settings is HIDDEN, not disabled: the user
    // saying "not this one" is the same request the uninstalled user makes
    // implicitly, so it takes the same answer. Checked FIRST — an explicit
    // choice outranks detection, and only `=== false` counts, so an absent
    // field changes nothing (D-203 seam).
    : h.userEnabled === false || h.orgEnabled === false ? 'hide'
      : h.enabled ? 'offer' : h.installed ? 'disable' : 'hide')

/** Only the engine's explicit classification authorizes sign-in advice. */
export const signedOutHire = (h: HireState | null | undefined): boolean =>
  h?.signedOut === true && familyOffer(h) === 'disable'

export const hireDisabledReason = (h: HireState | null | undefined, label: string): string =>
  signedOutHire(h)
    ? `${label} isn't signed in. Sign in to hire agents from it.${h?.reason ? ' ' + h.reason : ''}`
    : h?.reason ?? 'hiring is not enabled yet'

/** Plain-English seat cost wording for disabled chips and warned tooltips:
 *  `free`, `1 credit`, `2 credits` — never a bare `(-2)` tacked onto prose. */
export const seatCostLabel = (seat: number): string => {
  const n = fmtCredits(seat)
  return n === '0' ? 'free' : n === '1' ? '1 credit' : `${n} credits`
}

/** Formatted limit warning when every signed-in account for `tier` is at its
 *  usage limit (user 2026-12-08: hiring stays enabled and warns instead of
 *  disabling). Null when at least one signed-in account has room or no answer
 *  is loaded yet. */
export const hireTierLimitWarning = (tier: string): string | null =>
  formatLimitWarnings(hireTierLimitWarnings(tier))

/** Why one tier's tile is greyed: signed-out / disabled family reason.
 *  At-limit accounts no longer disable hiring (user 2026-12-08). */
export const hireTierDisabledReason = (_tier: string, h: HireState | null | undefined, label: string): string =>
  hireDisabledReason(h, label)

/** The provider entries as the hire surfaces read them: Claude and Codex are
 *  hirable when a registered account of theirs is switched on and signed in,
 *  although the engine's own default sign-in is signed out.
 *
 *  An engine through 4.6.0-alpha.1 (and every 4.5.x one a window can be
 *  connected to) marked them by its own sign-in alone. A headless engine is
 *  signed in to account folders, with its default profile empty, so each tile
 *  was greyed with "isn't signed in" while its agents ran on those accounts
 *  (user report 2026-11-14). The engine counts accounts itself from 4.6.0 on
 *  (`providers::payload`); this is the same rule for an engine that does not.
 *  Only an entry the engine classed `signed_out` is touched; an entry that is
 *  already hirable, hidden or turned off is returned as it came. Muse and
 *  OpenRouter count their logins and keys in the engine. */
export function providersWithAccounts(providers: ProviderInfo[], accounts: readonly AccountRegistryRow[] | null | undefined): ProviderInfo[] {
  if (!accounts?.length) return providers
  const signedIn = (provider: string) => accounts.some((a) => a.provider === provider && a.enabled !== false && !a.ambient
    && (a.auth === 'authenticated' || a.mode === 'apikey'))
  return providers.map((p) => (p.id === 'claude' || p.id === 'openai') && !p.hire_enabled && p.hire_reason === 'signed_out'
    && p.status?.installed && p.user_enabled !== false && signedIn(p.id)
    ? { ...p, hire_enabled: true, hire_reason: null, reason: null } : p)
}

/** The `/api/providers` entry narrowed to what any presence question needs.
 *  Lived inline in OrgCanvas until D-202 gave a second and third surface the
 *  same question; one derivation, so no caller can decide `installed`
 *  differently from the hire strips. */
// Rust omits uninstalled harnesses. Only a completed discovery makes a missing
// row positive absence; loading/failed/older payloads retain the unknown rule.
export const hireOf = (p: ProviderInfo | null | undefined, absenceKnown = false, orgEnabled?: boolean): HireState | null =>
  (p ? { enabled: !!p.hire_enabled, installed: !!p.status?.installed,
         reason: p.reason, signedOut: p.hire_reason === 'signed_out', previewTiers: p.preview_tiers,
         userEnabled: p.user_enabled, orgEnabled,
         reserve: p.reserve ?? null,
         offeredTiers: (p.tiers ?? []).map((t) => t.tier) }
    : absenceKnown || orgEnabled === false ? { enabled: false, installed: false, reason: null, orgEnabled } : null)

/** Offer verdict for one Codex tier. A LEGACY token (gpt-reserve) is never
 *  offered — 'hide', unconditionally, whatever the payload says: it is not a
 *  tier any more, and the ruling that removed it ("dont just grey out the
 *  reserve token. remove it entirely", 2026-09-02) already wanted it gone
 *  rather than greyed. Always-offered tiers (Astra included, since
 *  2026-09-24) follow the family verdict. A known tier outside that set
 *  would be a conditional rollout and fail closed unless the backend's fresh
 *  account inventory put it in the provider's tier rows; none exists today. */
const codexTierOfferBase = (
  h: HireState | null | undefined, tier: string,
): FamilyOffer => {
  if (tierHiddenAsLegacy(tier)) return 'hide'
  const base = familyOffer(h)
  if (signedOutHire(h)) return h?.previewTiers && !h.previewTiers.includes(tier) ? 'hide' : 'disable'
  return !CODEX_ALWAYS_TIERS.includes(tier)
    && !h?.offeredTiers?.includes(tier) ? 'hide' : base
}

/** Offer verdict for one Antigravity tier: an opt-in legacy tier (Gemini Pro)
 *  hides while "show legacy models" is off, and a CONDITIONAL tier (Argon, Krypton, Neon and Carbon)
 *  hides until the payload's tier rows include it — no evidence, no offer.
 *  Everything else follows the family verdict. */
const antigravityTierOfferBase = (
  h: HireState | null | undefined, tier: string,
): FamilyOffer => {
  if (optInLegacyHidden(tier)) return 'hide'
  if (signedOutHire(h)) return h?.previewTiers && !h.previewTiers.includes(tier) ? 'hide' : 'disable'
  if (CONDITIONAL_ANTIGRAVITY_TIERS.includes(tier)
    && !h?.offeredTiers?.includes(tier)) return 'hide'
  return familyOffer(h)
}

/** Offer verdict for one Claude tier: a CONDITIONAL tier (Mythos) hides until the payload's Claude rows
 *  include it — no evidence, no offer, also while the family itself is hirable or signed out. Every other
 *  Claude tier follows the family verdict, as before. */
const claudeTierOfferBase = (
  h: HireState | null | undefined, tier: string,
): FamilyOffer => {
  if (optInLegacyHidden(tier)) return 'hide'
  if (CONDITIONAL_CLAUDE_TIERS.includes(tier) && !h?.offeredTiers?.includes(tier)) return 'hide'
  return familyOffer(h)
}

/** Offer verdict for one Muse tier: every Muse tier is conditional — no
 *  evidence (the tier is not among the payload's Muse rows), no offer. */
const museTierOfferBase = (
  h: HireState | null | undefined, tier: string,
): FamilyOffer => (signedOutHire(h) ? 'disable'
  : !h?.offeredTiers?.includes(tier) ? 'hide' : familyOffer(h))

/** A LEGACY TIER LEAVES THE HIRE TOKENS WHEN ITS HARNESS CANNOT HIRE (USER 2026-12-01 09:16:17Z mc5d4db0ad799 "also
 *  dont show legacy models that are permanently disabled in the disabled hire tokens when the associated provider
 *  harness isnt signed in"): where a current tier would sit greyed (not signed in, not enabled), an opt-in legacy
 *  tier is hidden, even with "Show legacy models" on. Greying for spent accounts (`spentGate`, after this) stays.
 *  Every family verdict goes through it, so every hire surface agrees. */
export const legacyWithoutHarness = (tier: string, verdict: FamilyOffer): FamilyOffer =>
  verdict === 'disable' && isOptInLegacy(tier) ? 'hide' : verdict
export const codexTierOffer = (h: HireState | null | undefined, tier: string): FamilyOffer =>
  legacyWithoutHarness(tier, codexTierOfferBase(h, tier))
export const antigravityTierOffer = (h: HireState | null | undefined, tier: string): FamilyOffer =>
  legacyWithoutHarness(tier, antigravityTierOfferBase(h, tier))
export const claudeTierOffer = (h: HireState | null | undefined, tier: string): FamilyOffer =>
  legacyWithoutHarness(tier, claudeTierOfferBase(h, tier))
export const museTierOffer = (h: HireState | null | undefined, tier: string): FamilyOffer =>
  legacyWithoutHarness(tier, museTierOfferBase(h, tier))

/** One tier's verdict by its family and the per-tier rollout gates alone. A
 *  chooser with its own list of what can run reads this one (the desk's model
 *  picker: the running model must stay clickable there, to cancel a queued
 *  change, whatever its accounts' limits). */
export const modelTierOffer = (provider: string, hire: HireState | null | undefined,
  tier: string): FamilyOffer =>
  provider === 'codex' ? codexTierOffer(hire, tier)
    : provider === 'antigravity' ? antigravityTierOffer(hire, tier)
    : provider === 'muse' ? museTierOffer(hire, tier)
    : provider === 'claude' ? claudeTierOffer(hire, tier)
    : optInLegacyHidden(tier) ? 'hide' : legacyWithoutHarness(tier, familyOffer(hire))

/** Shared hire-sheet and context-menu eligibility: only missing/signed-out/
 *  disabled harnesses hide or disable; at-limit signed-in accounts stay
 *  offered with warnings (user 2026-12-08). */
export const hireTierOffer = (provider: string, hire: HireState | null | undefined,
  tier: string): FamilyOffer => modelTierOffer(provider, hire, tier)

export interface HireProviders {
  claudeHire?: HireState | null
  codexHire?: HireState | null
  antigravityHire?: HireState | null
  openrouterHire?: HireState | null
  langserverHire?: HireState | null
  museHire?: HireState | null
}

/** The same family order and tier registry as the hire sheet. `listed` (the
 *  default) is the order menus show, the dearest first; `default` is the
 *  order a default is taken from (Quick chat's first offered model). */
export const hireTierChoices = (h: HireProviders, order: 'listed' | 'default' = 'listed') => [
  { provider: 'claude', tiers: familyTiers('claude', order)!, hire: h.claudeHire },
  { provider: 'codex', tiers: familyTiers('codex', order)!, hire: h.codexHire },
  { provider: 'antigravity', tiers: familyTiers('antigravity', order)!, hire: h.antigravityHire },
  // the Muse family's state is the module's own (`setMuseProvider`) when a
  // caller has none of its own to pass
  { provider: 'muse', tiers: familyTiers('muse', order)!, hire: h.museHire ?? museHireState },
  { provider: 'openrouter', tiers: openrouterTierIds(), hire: h.openrouterHire },
  { provider: 'langserver', tiers: langserverTierIds(), hire: h.langserverHire },
].flatMap(({ provider, tiers, hire }) => tiers.map(tier => {
  const offer = hireTierOffer(provider, hire, tier)
  return {
    tier, offer,
    reason: hire?.reason ?? 'hiring is not enabled yet',
    warning: offer === 'offer' ? hireTierLimitWarning(tier) : null,
  }
})).filter(choice => choice.offer !== 'hide')

/* ---------------- conditional tiers the payload currently offers (Argon, Krypton, Neon and Carbon)
   For surfaces that have no HireState of their own (the bearer rehire list).
   OrgCanvas feeds it from the same providers poll the hire strips read, so
   both answer from one payload. Subscribable, so a list re-renders the
   moment agy starts listing the model. */
let offeredConditional: string[] = []
export const isOptInLegacy = (tier: string): boolean => OPT_IN_LEGACY_TIERS.includes(tier)
  || (SUCCEEDED_LEGACY_TIERS[tier] !== undefined && offeredConditional.includes(SUCCEEDED_LEGACY_TIERS[tier]))
const succeededLegacyKey = (): string =>
  Object.values(SUCCEEDED_LEGACY_TIERS).filter((s) => offeredConditional.includes(s)).join(',')
const conditionalSubs = new Set<() => void>()
const showLegacySubs = new Set<() => void>()
export const setOfferedConditionalTiers = (
  tiers: { tier: string }[] | null | undefined,
): void => {
  const next = CONDITIONAL_ANTIGRAVITY_TIERS.filter(
    (t) => (tiers ?? []).some((r) => r.tier === t))
  if (next.join(',') === offeredConditional.join(',')) return
  const prevSucceeded = succeededLegacyKey()
  offeredConditional = next
  for (const fn of [...conditionalSubs]) fn()
  if (prevSucceeded !== succeededLegacyKey()) {
    for (const fn of [...showLegacySubs]) fn()
  }
}
/** The conditional Claude tiers (Mythos) the Claude provider's payload rows currently list, for the same
 *  surfaces. Its own store: Antigravity's rows are no evidence for a Claude tier, nor the other way round. */
let offeredClaude: string[] = []
export const setOfferedClaudeTiers = (
  tiers: { tier: string }[] | null | undefined,
): void => {
  const next = CONDITIONAL_CLAUDE_TIERS.filter(
    (t) => (tiers ?? []).some((r) => r.tier === t))
  if (next.join(',') === offeredClaude.join(',')) return
  offeredClaude = next
  for (const fn of [...conditionalSubs]) fn()
}
const subscribeConditional = (fn: () => void): (() => void) => {
  conditionalSubs.add(fn)
  return () => { conditionalSubs.delete(fn) }
}
const offeredConditionalKey = (): string =>
  offeredConditional.join(',') + '|' + offeredClaude.join(',') + '|' + catalogRevision
export const useOfferedConditionalTiers = (): string =>
  useSyncExternalStore(subscribeConditional, offeredConditionalKey)
/** Re-read the account's `agy models` list each time a model choice opens
 *  (`open` turns true, or the surface mounts open), so a conditional tier
 *  agy just started listing shows up while the user is choosing. */
export const useAgyModelsRefresh = (open = true): void => {
  useEffect(() => { if (open) refreshAgyModels() }, [open])
}
/** a conditional tier the payload does not (yet) offer (Muse's included) */
export const conditionalTierHidden = (tier: string): boolean =>
  (CONDITIONAL_ANTIGRAVITY_TIERS.includes(tier) && !offeredConditional.includes(tier))
  || (CONDITIONAL_CLAUDE_TIERS.includes(tier) && !offeredClaude.includes(tier))
  || (MUSE_TIERS.includes(tier) && !(museHireState?.offeredTiers ?? []).includes(tier))

/* ---------------- the Muse provider entry, adopted from the canvas's providers poll
   (like the OpenRouter and Language model server registries): the hire strips, the
   switch lists and every surface without a HireState of its own read its offer
   from here, so a tier appears the moment the account's catalog lists it. */
let museHireState: HireState | null = null
/** every Muse login as the payload last described it (`muse.logins`) */
let museLoginDocs: MuseLoginDoc[] = []
const museSubs = new Set<() => void>()
export const setMuseProvider = (p: ProviderInfo | null | undefined): void => {
  const next = hireOf(p)
  const logins = p?.muse?.logins ?? []
  if (JSON.stringify([next, logins]) === JSON.stringify([museHireState, museLoginDocs])) return
  museHireState = next
  museLoginDocs = logins
  for (const fn of [...museSubs]) fn()
}
const subscribeMuse = (fn: () => void): (() => void) => {
  museSubs.add(fn)
  return () => { museSubs.delete(fn) }
}
const museKey = (): string => JSON.stringify([museHireState, museLoginDocs])
/** the Muse family's hire state, re-rendering when the payload changes it */
export const useMuseHire = (): HireState | null => {
  useSyncExternalStore(subscribeMuse, museKey)
  return museHireState
}

/* ---------------- one Muse login's own offer (independent review 2026-10-13)
   A Muse seat is placed and tuned by the login it runs on: its model must be
   in THAT login's catalog and its levels are that model's row there, the
   pinned version's when it has one. The user's own login is neither a
   prerequisite nor a stand-in for another's. These read the payload's
   `muse.logins` (the canvas adopts it with `setMuseProvider`), so no surface
   starts a load of its own; the engine checks the same thing again at the
   door. */

/** the login a seat lands on, as `muse.logins` keys it: an account id, or
 *  null for the user's own (`''`, `primary`, `default`, `muse/primary`) */
export const museLoginKey = (account: string | null | undefined): string | null =>
  !account || account === 'primary' || account === 'default' || account.endsWith('/primary') ? null : account

/** One login's document, or undefined when the payload has none for it. */
export const museLogin = (account: string | null | undefined,
  logins: MuseLoginDoc[] = museLoginDocs): MuseLoginDoc | undefined =>
  logins.find((l) => l.account === museLoginKey(account))

/** the row of `tier`'s exact model on one login: the pinned `version`'s, else
 *  the latest model's (the one an unpinned seat runs) */
const museRow = (login: MuseLoginDoc | undefined, tier: string, version?: string | null): MuseModelLevels | undefined => {
  const t = login?.tiers?.[tier]
  return (version ? t?.versions?.[version] : t?.latest) ?? undefined
}

/** Whether the login `account` offers `tier` (pinned `version`, else the
 *  latest model): true or false, or undefined while its catalog is not known.
 *  A signed-out login offers nothing. */
export const museOffersOn = (tier: string, version: string | null | undefined, account: string | null | undefined,
  logins: MuseLoginDoc[] = museLoginDocs): boolean | undefined => {
  const login = museLogin(account, logins)
  if (!login) return undefined
  if (login.state === 'signed_out') return false
  if (login.state !== 'ready') return undefined
  return museRow(login, tier, version) !== undefined
}

/** The levels `tier`'s exact model takes on the login `account` (its own
 *  catalog row, the pinned version's included), lowest first; undefined while
 *  that is not known or the login does not offer it (the bar then shows every
 *  level and the engine refuses one the model does not take). */
export const museEffortLevels = (tier: string, version: string | null | undefined, account: string | null | undefined,
  logins: MuseLoginDoc[] = museLoginDocs): string[] | undefined =>
  museRow(museLogin(account, logins), tier, version)?.efforts

/** Why the login `account` cannot run `tier` (version), in words, or null
 *  when it can or that is not known (the engine decides at the door). */
export const museUnofferedWhy = (tier: string, version: string | null | undefined, account: string | null | undefined,
  logins: MuseLoginDoc[] = museLoginDocs): string | null => {
  const login = museLogin(account, logins)
  const who = museLoginKey(account) ? `the Muse account ${museLoginKey(account)}` : 'The signed-in Muse login'
  if (!login) return null
  if (login.state === 'signed_out') return `${who} is signed out`
  if (login.state !== 'ready') return null
  return museRow(login, tier, version) ? null
    : `${who} does not offer ${tierLabel(tier)}${version ? ' ' + version : ''}`
}

/** D-202: is this provider part of the product on this machine AT ALL?
 *
 *  USER RULING 2026-08-30: if codex isn't installed at all, then codex
 *  shouldn't appear anywhere in the UI whatsoever; it should be entirely
 *  absent — and the same for the other optional provider. So the question
 *  D-199 asked of the hire strips
 *  is now asked of every surface, and it is deliberately THE SAME QUESTION —
 *  `familyOffer`'s 'hide' verdict, not a second test that could drift from it.
 *  The specific defect this shape prevents is a greyed-out Codex chip on a
 *  machine that has never had Codex: "absent" and "signed out" are different
 *  claims and only one function may decide which is which.
 *
 *  ⚠ IT DOES NOT COVER CLAUDE'S EXCEPTION, and must not. The user kept one:
 *  "with claude, since orgtree is built around it, do show that its not
 *  installed on the accounts page, but make it a very small piece of ui."
 *  That is one line in one panel, written where it lives (accounts.tsx)
 *  rather than as a flag here — a general "except sometimes" in this function
 *  would be a licence for the next surface to keep Claude too.
 *
 *  UNKNOWN MEANS SHOWN, and that is a choice rather than a fallthrough.
 *  `familyOffer`'s long note has the reasoning; the short form is that
 *  `getProviders` swallows its own failure, so an unresolved payload is null
 *  FOREVER rather than briefly, and erasing a provider the user actually has
 *  is a worse failure than briefly showing one they lack. The server refuses
 *  the click either way (`provider_hire_gate`, all five doors). */
export const providerShown = (h: HireState | null | undefined): boolean =>
  familyOffer(h) !== 'hide'

/** Which provider families this machine exposes, by the id `providerOf`
 *  returns. Built once per surface that has the payload and threaded down, so
 *  a panel and the card behind it cannot disagree. */
export type ProviderPresence = Record<ProviderId, boolean>

/** Optimistic default for a surface whose payload has not arrived (or that
 *  has no access to one): everything shown, matching `providerShown(null)`. */
export const ALL_PRESENT: ProviderPresence = {
  claude: true, openai: true, google: true, openrouter: true, langserver: true, muse: true }

/** Model switchers consume the very same org/discovery verdict as hire chips.
 * Current selections are retained separately by tierShown(..., keep). */
export const presenceOfHires = (h: HireProviders): ProviderPresence => ({
  claude: providerShown(h.claudeHire), openai: providerShown(h.codexHire),
  google: providerShown(h.antigravityHire), openrouter: providerShown(h.openrouterHire),
  langserver: providerShown(h.langserverHire), muse: providerShown(h.museHire),
})

export const presenceOf = (p: {
  claude?: ProviderInfo | null
  openai?: ProviderInfo | null
  google?: ProviderInfo | null
  openrouter?: ProviderInfo | null
  langserver?: ProviderInfo | null
  muse?: ProviderInfo | null
}): ProviderPresence => ({
  claude: providerShown(hireOf(p.claude)),
  openai: providerShown(hireOf(p.openai)),
  google: providerShown(hireOf(p.google)),
  // the OpenRouter entry's `installed` is "a key is stored" — an absent key
  // hides the family exactly as an absent CLI hides Codex (D-202); the
  // settings page stays the one place it is offered, as the install door
  openrouter: providerShown(hireOf(p.openrouter)),
  // the entry exists once a server does; until then there are no tiers to show
  langserver: providerShown(hireOf(p.langserver)),
  // the entry exists once Muse Code is installed (no entry: never shown)
  muse: p.muse != null && providerShown(hireOf(p.muse)),
})

/** The same, straight off the `/api/providers` payload, for surfaces that
 *  poll it themselves rather than being handed three `ProviderInfo`s. `null`
 *  (unresolved, or a backend too old to serve the route) is ALL_PRESENT. */
export const presenceOfPayload = (
  p: { providers: ProviderInfo[] } | null | undefined,
): ProviderPresence => (p == null ? ALL_PRESENT : presenceOf({
  claude: p.providers.find((v) => v.id === 'claude'),
  openai: p.providers.find((v) => v.id === 'openai'),
  google: p.providers.find((v) => v.id === 'google'),
  openrouter: p.providers.find((v) => v.id === 'openrouter'),
  langserver: p.providers.find((v) => v.id === 'langserver'),
  muse: p.providers.find((v) => v.id === 'muse'),
}))

/** Should a TIER appear in a list on this machine?
 *
 *  `keep` is the escape hatch every such list needs: a node's OWN tier stays
 *  visible even if its provider has since been uninstalled. Two reasons, and
 *  the second is a bug rather than a nicety. It is TRUE — that agent is
 *  running on that provider, so hiding it would make the UI lie about what is
 *  in front of you. And these lists are `<select>` values: drop the option
 *  that equals the current value and the control renders blank, which turns
 *  "look at this agent's settings" into a silent model change on save. */
export const tierShown = (
  pres: ProviderPresence, tier: string, keep?: string | null,
): boolean => tier === keep || pres[providerOf(tier)]

export interface AutopsyModelOption {
  tier: string
  label: string
  seat?: number
}

export interface AutopsyModelGroup {
  label: string
  models: AutopsyModelOption[]
}

/** Available configured provider models for the auto-autopsy selector.
 *  Sourced from /api/providers payload, explicitly excluding 'fable', and
 *  'mythos' with it (the same model for verified organizations; USER
 *  2026-11-19 m434ffd1cf05f, question 3).
 *  Only providers with hire_enabled === true are offered.
 */
export function availableAutopsyModels(
  payload: { providers: ProviderInfo[] } | null | undefined,
  currentValue?: string | null,
): AutopsyModelGroup[] {
  const excluded = (tier: string): boolean =>
    catalogExcludeAutopsy.has(tier) || tier === 'fable' || tier === 'mythos'
  const normCurrent = currentValue && currentValue !== 'fable' ? currentValue : null
  if (!payload?.providers) {
    const defaultModels: AutopsyModelOption[] = TIERS_LISTED
      .filter((t) => !excluded(t) && !tierHiddenAsLegacy(t))
      .map((t) => ({
        tier: t,
        label: tierLabel(t),
        seat: anyTierSeat(t),
      }))
    return [{ label: 'Claude', models: defaultModels }]
  }

  const groups: AutopsyModelGroup[] = []
  let foundCurrent = false

  for (const p of payload.providers) {
    if (!p.hire_enabled) continue
    const models: AutopsyModelOption[] = []
    for (const t of p.tiers || []) {
      if (excluded(t.tier)) continue // ⚠ FABLE NOT SELECTABLE (ruling 2026-09-03), NOR MYTHOS
      // not a tier any more (gpt-reserve), or an opt-in legacy tier with the
      // toggle off — but a CONFIGURED value is kept, like every other list
      if (tierHiddenAsLegacy(t.tier) && t.tier !== normCurrent) continue
      if (t.tier === normCurrent) foundCurrent = true
      models.push({
        tier: t.tier,
        label: (t.label ?? tierLabel(t.tier)) + legacyMark(t.tier),
        seat: t.seat ?? anyTierSeat(t.tier),
      })
    }
    if (models.length > 0) {
      groups.push({
        label: p.label || PROVIDER_LABEL[p.id] || p.id,
        models,
      })
    }
  }

  if (normCurrent && !foundCurrent) {
    groups.unshift({
      label: 'Configured (unavailable)',
      models: [{
        tier: normCurrent,
        label: `${tierLabel(normCurrent)} (unavailable)`,
        seat: anyTierSeat(normCurrent),
      }],
    })
  }

  return groups
}

// ---------------------------------------------------------------- view types
// The canvas overlays the payload's TreeNode with synthetic cards — the eye
// root, the draft card, live lineage bearers — plus flatten()'s plumbing.
// One structural type covers every card; fields absent on some card kinds
// are optional and consumers guard (or assert) exactly where the JS did.
export interface CanvasNode {
  dnd?: boolean
  dnd_next_turn?: boolean
  peer_mail?: boolean
  /** 'project' for a project node (TreeNode's) */
  kind?: 'project'
  /** TreeNode's theme fields, carried through by the spread in withDraftTree */
  theme_color?: string | null
  theme_icon?: string | null
  /** an uploaded icon's SHA-256 (its cache key); drawn instead of theme_icon */
  theme_icon_custom?: string | null
  hidden_retired_children?: number
  lineage_loaded?: boolean
  lineage_revision?: string
  consultable_predecessor?: TreeNode['consultable_predecessor']
  id: string
  state: NodeState | 'draft' | 'user'
  /** null only on the eye root */
  tier: string | null
  /** multi-account: the bound account id, a missing:<provider> park, or
   *  absent pre-cutover (projected from the tree payload) */
  account?: string | null
  account_tint_ordinal?: number
  account_label?: string
  /** Used by session actions; synthetic or freshly compacted seats omit it. */
  session_id?: string
  children: CanvasNode[]
  title?: string
  /** set by flatten(): the parent card's id (null on the eye root) */
  parent?: string | null
  /** lineage pseudo-cards: the successor node this bearer floats beside */
  isBearerOf?: string
  bearerIndex?: number
  // --- the TreeNode surface the canvas reads (synthetic cards carry a subset)
  seat?: number
  grant?: number
  free?: number | null
  model_id?: string
  scope?: CanvasScope
  /** the agent's own (unclamped) choices: what its ⚙ edits */
  configured_scope?: CanvasScope
  /** what a turn would ACTUALLY launch with: scope.effort, else the org
   *  default, else "" (no --effort flag). Derived server-side so the control
   *  cannot disagree with the runtime — ledger.Org.effective_effort */
  effort_effective?: string
  effort_current?: string | null
  pending_effort?: string | null
  /** Accepted running-turn speed override; null/absent means unknown or idle. */
  fast_mode_current?: boolean | null
  cost_usd?: number
  occupancy?: number | null
  /** …and it was estimated, not measured (post-compaction, pre-next-turn) */
  occupancy_est?: boolean
  /** the session holds only its own summary until the next turn — no compact
   *  button, because the endpoint refuses it */
  compacted_unrun?: boolean
  /** Unseen @user mention projected for desk-level notification handling. */
  user_mention?: TreeNode['user_mention']
  context_window?: number | null
  charter?: string | null
  team_charter?: string | null
  mail_pending?: number
  /** a project's handed-but-unacked queue jobs (ack mode in flight); 0 for an agent */
  mail_held?: number
  /** a project's open dead letters (ack-queue jobs out of attempts); 0 for an agent */
  dead_letters?: number
  /** a project's newest kept fire (its Recently Fired re-reads when it moves) */
  last_fire?: number | null
  limit_locked?: boolean
  last_status?: NodeStatus | null
  prev_status?: NodeStatus | null
  inflight_at?: string | null
  /** D-234: the model switch queued behind the running turn (TreeNode's) */
  pending_switch?: PendingSwitch | null
  pending_account?: { account: string; from: string; by: string; at: string } | null
  last_denials?: TreeNode['last_denials']
  last_approvals?: TreeNode['last_approvals']
  turns?: TreeNode['turns']
  frozen?: TreeNode['frozen']
  /** ⭐ the accounts this frozen agent could be continued on (TreeNode's) */
  continue_accounts?: TreeNode['continue_accounts']
  halt?: TreeNode['halt']
  halt_queued?: number
  audiences_held?: string[]
  audiences_explicit?: string[]
  audiences_inherited?: { grantor: string; project: string }[]
  bearer_state?: TreeNode['bearer_state']
  generation?: number
  lineage?: TreeNode['lineage']
  /** §4.8 — the ARCHIVED-SUMMARY surface. A card reaches the canvas by
   *  spreading its tree entry, so these ride along; they are declared here so
   *  the type says what a card can actually read. `lineage_count` and
   *  `read_only` stand in for `lineage` and `scope` on a seat whose detail was
   *  omitted — go through `lineageCount`/`readOnlyAgent`, never these directly
   *  — and `detail_rev` is what keys the detail cache. */
  detail?: boolean
  charter_line?: string | null
  lineage_count?: number
  read_only?: boolean
  detail_rev?: string | null
  busy?: boolean
  /** When the running turn was admitted (TreeNode's); null while idle. */
  turn_started_at?: string | null
  /** Normal tree-feed placement; never inferred from preference or runtime. */
  session_placement?: TreeNode['session_placement']
  antigravity_transport?: TreeNode['antigravity_transport']
  agy_transport?: TreeNode['agy_transport']
  agy_transport_fallback_reason?: TreeNode['agy_transport_fallback_reason']
  /** D-201 warm-process cache state. Synthetic canvas cards never have one. */
  proc_warm?: boolean
  proc_live?: boolean
  proc_relaunch?: boolean
  proc_relaunch_reason?: string | null
  /** D-201 manual warm-process exclusion and backend-owned control gate. */
  proc_paused?: boolean
  proc_control_enabled?: boolean
  proc_control_action?: 'start' | 'stop' | null
  proc_control_reason?: string | null
  mcp_tool_count?: number | null
  last_turn_mcp_tool_count?: number | null
  mcp_tool_count_provider?: string
  mcp_tool_count_source?: string | null
  mcp_tool_count_reason?: string | null
  mcp_readiness_waiting?: boolean
  mcp_readiness_state?: string | null
  mcp_readiness_reason?: string | null
  cache_forecast?: CacheForecast | null
  /** effective cheap-compact setting for THIS node (org default merged
   *  with its own scope override) — resolved backend-side, because the
   *  org value alone would be wrong on any node that overrides it. */
  cheap_compact_on?: boolean
  /** the compactor's occupancy threshold (fraction, 0.05..0.95) for THIS
   *  node; null when the compactor is off, absent on a backend that does
   *  not report it. The mid-turn banner gates on it (user ruling
   *  2026-09-02 19:19Z). */
  cheap_compact_occ?: number | null
  /** G4: server-derived, from the supervisor's live tail (absent on the
   *  synthetic cards — eye root, draft, bearers — which never run turns) */
  activity?: ActivityInfo
  /** F-04/F-05: the ask card this node shows (ledger.node_ask) */
  ask?: AskInfo | null
  elicitations?: AskInfo[]
  native_tool_harness?: string | null
  /** FR-03: presented documents — metadata only; the reader fetches the
   *  body on open */
  documents_count?: number
  documents?: { id: string; title: string; at: string; viewed_at?: string | null; format?: 'markdown' | 'html'; bytes?: number }[] | null
  /** FR-01: parked while the user drives this session from another device */
  remote_controlled?: { at?: string } | null
  waiting?: boolean
  /** queued behind the machine-wide concurrent-turn limit (see TreeNode) */
  queued_for_slot?: TreeNode['queued_for_slot']
  /** a language model server loading this turn's model first (see TreeNode) */
  loading_model?: TreeNode['loading_model']
  responding?: boolean
  phase?: string | null
  /** which account actually served the last turn (resolved at spawn) */
  ran_as?: string | null
  /** "fallback 2 · <uuid>" when that account is a fallback row, else null */
  ran_as_label?: string | null
  /** item 12: which pool a luna is actually on (live or last turn) */
  codex_route?: CodexRouteInfo | null
  /** which account is serving the inference running RIGHT NOW — backend-
   *  composed, and null unless it should be shown (see `ServingAccount`) */
  serving_account?: ServingAccount | null
  queued?: number
  /** concurrently running subagents (Task/Agent calls in flight) — desk
   *  header shows it beside the working clock, only when > 0 */
  tasks?: number
  /** background subagents (TreeNode.bg_tasks) — FR-2's progress panel */
  bg_tasks?: number
  helper_count?: number
  last_error?: string | null
  /** TreeNode.created: when the node was hired; the Activity tab's age (bar scale tier) starts here */
  created?: string
}

/** a bearer pseudo-card carries a stub scope ({tools:{}, add_dirs:[]}),
 *  so the canvas-side scope is NodeScope with everything but the two
 *  always-present lists optional */
export interface CanvasScope {
  /** this agent's own cheap-compaction override; absent = inherit the org's */
  auto_cheap_compact?: { enabled?: boolean; occ?: number } | null
  fast_mode?: boolean
  peer_mail?: boolean
  add_dirs: DirGrant[]
  tools: Partial<ToolGrant>
  permission_mode?: string
  org_visibility?: string
  effort?: string
  /** the model VERSION pinned inside the tier — a gear-only subcategory,
   *  never a chip (ledger.MODEL_VERSIONS). Absent = the tier's latest. */
  model_version?: string
  /** item 12: a luna's pool order — reserve first or plan first; absent uses
   *  the app-wide default */
  account_fallback?: boolean
  prefer_reserve?: boolean
  /** where its CLI runs among the user's Windows sessions: absent = any
   *  signed-in session (NodeScope.session) */
  session?: string | string[]
}

/** the app-level event feeds OrgCanvas rides (produced by App's WS handler) */
export interface PulseEvent { node: string; event: string; t: number }
export interface StreamEvent {
  shell_output_clear?: boolean
  shell_output?: import('../shelloutput').ShellOutputFrame | null
  tool_tokens?: import('../types').ToolTokenCount[]
  turn_started_at?: string | null
  stream_order?: number
  convo_rows?: import('../types').ChatMessage[]
  draft_clear?: boolean
  thinking_clear?: boolean
  tool_writing?: import('../types').ChatTransient[]
  assistant_row?: unknown
  committed_row?: import('../types').ChatMessage
  reply_quote?: string
  event_id?: string
  segments?: unknown
  delivery?: unknown
  node: string
  /** 'delta' | 'thinking' | 'thinking_start' | 'text' | 'tool' (supervisor.py
   *  stream()) + 'steered' (api.py) — open: built from untyped WS JSON.
   *  'thinking_start' carries no text: it marks the block opening, which is
   *  the only signal that survives when the reasoning is sealed. */
  kind: string
  text: string
  sticky?: boolean
  t: number
  /** tool_use_id on a 'tool' event — see LiveRow.id */
  id?: string
}
export interface MailEvent { from: string; to: string; t: number }
// ActivityInfo moved to types.ts with G4 — it is a TREE PAYLOAD field now, not
// a client-side accumulation, and types.ts may not import from here (this file
// imports from it). Re-exported so existing importers are untouched.
export type { ActivityInfo } from '../types'
/** `quiet`: the caller reports the failure itself (the bulk cheap-compaction
 *  summary), so the shared wrapper must not also toast "error: …" for it. */
export interface OpOptions { quiet?: boolean }
export type OpFn = (body: OpRequest, opts?: OpOptions) => Promise<OpResult>
/** a chat chip's mail pointer — routed to whichever box holds the mail */
export type MailLinkFn = (
  m: { id?: string | null; to?: string | null } | null | undefined,
) => void
/** a chat chip's DOCKET pointer — the item a work write acted on, taken from
 *  the tool result rather than inferred from the chip's text (user request
 *  2026-09-05: an update should carry a button that opens the item, the way a
 *  mail send carries one that opens the mail) */
export type WorkLinkFn = (
  w: { slug?: string | null } | null | undefined,
) => void
/** the webmail row: MailEntry plus the decorations MailList's callers add */
export type MailRow = MailEntry & {
  to?: string                   // outgoing rows
  _wait?: boolean               // decorated inside MailList (pending group)
  _wait0?: boolean              // org-mailbox pre-split unread flag
  _by?: string                  // org-mailbox outbound attribution
  _delivered?: string[]         // org-mailbox received: the agents it was delivered to
  /** the hub thread an org-mailbox row is in (4.9.0, the entry's `thread`); absent for the main conversation */
  _thread?: string
  /** an ASK riding the inbox as its own mail row (user ruling 2026-08-04):
   *  the reading pane renders the response UI as the body instead of the
   *  reply UI. Never sent to markRead — it is not a real mail id. */
  _ask?: AskInfo
  /** F-06: @net: outbound delivery state (org-mailbox out rows) */
  _state?: 'queued' | 'sent' | 'delivered' | 'read' | 'failed'
  _state_at?: string
  /** §10: wire-failure note copied off the spool entry (queued rows only) */
  _tries?: number
  _err?: string
}

// world-space geometry primitives
export interface Pt { x: number; y: number }
export interface Spring extends Pt { vx: number; vy: number }
export interface View { x: number; y: number; z: number }
export interface DraftState {
  parent: string | null
  tier: string
  /** a draft PROJECT card (newproject.tsx; user 2026-10-17 19:14Z), placed
   *  like a hire draft; its tier is the PROJECT_DRAFT sentinel */
  project?: boolean
  /** F-03 side hire: the draft is a SIBLING placed to `side` of `anchor` —
   *  the hire lands under the same superior, and after birth a reorder pins
   *  the chosen ordering (left = before, right = after). */
  beside?: { anchor: string; side: 'left' | 'right' }
  /** FR-25 insert superior (reworked 2026-08-19): the draft WRAPS `anchor`
   *  in the preview tree — it takes the anchor's own slot with the anchor
   *  hanging beneath it (dashed edges above AND below), so the preview IS the
   *  post-splice shape and confirming causes no reflow. Nothing real changes
   *  until confirm, when the hire op carries `above` and the SERVER splices
   *  atomically (hire + ordinal pin + move in one save). `move()` is
   *  budget-neutral, so the fresh hire never needs spare grant to absorb the
   *  anchor. */
  above?: { anchor: string }
}
/** the staged pre-hire permissions (DraftScopeModal → confirmDraft); also
 *  the shape of the would-inherit prefill, whose tools may lack mcp */
export interface DraftScope {
  team_charter?: string
  permission_mode?: string
  model_version?: string
  session?: string | string[]
  peer_mail?: boolean
  account_fallback?: boolean
  fast_mode?: boolean
  auto_cheap_compact?: { enabled?: boolean; occ?: number }

  add_dirs: DirGrant[]
  tools: Partial<ToolGrant>
  org_visibility: string
  effort?: string
  /** item 12: a luna draft's pool order; undefined = the app-wide default */
  prefer_reserve?: boolean
  /** multi-account: explicit account binding for the new hire */
  account?: string
  /** the hire dialog's Harness row: the harness the new seat is pinned to,
   *  chosen for the model `harness_tier` (another model drops it) */
  harness?: string
  harness_tier?: string
}
export interface Pile {
  key: string
  parent: string
  kind: 'a' | 'c'
  list: string[]
  front: string
  /** Includes omitted direct siblings while the picker is closed. */
  total?: number
}
/** a live-feed row: a StreamEvent copy or a folded thought line */
export interface LiveRow {
  event_id?: string
  /** THE SHARED DURABLE IDENTITY (user ruling 2026-09-11) — the CLI/journal
   *  record uuid this live row's own durable twin will carry, stamped by the
   *  emitter and carried through the reply-snapshot projection
   *  (reply_events._annotate). Present only when the emitter knew it; absent
   *  on rows that kept the server's per-row `live:` counter, and the dedup
   *  guard simply skips those. `event_id` cannot serve: the projection
   *  rewrites it per row, hashing the quoted text, and the live copy is the
   *  capped one. */
  native_event_id?: string
  segments?: unknown
  delivery?: unknown
  kind: string
  text: string
  secs?: number
  sticky?: boolean
  /** render-inline-html-custom-responses: a `kind: "text"` row that is
   *  slash-command stdout, not agent prose — see types.ts LiveRowPayload
   *  for why this is a separate field rather than a distinct `kind`. */
  cmd_output?: boolean
  _at?: number
  node?: string
  t?: number
  /** the CLI's tool_use_id on a 'tool' row — identity, so reconciliation
   *  against the transcript's chip does not have to compare rendered strings */
  id?: string
  /** the server's per-node monotonic row id — the RENDER key. An index key
   *  renames every row below one that retires from the middle (or falls off
   *  the head), remounting them; `n` names the row itself. */
  n?: number
  /** the live copy was capped at emit time; the durable twin carries it whole */
  truncated?: boolean
  /** server stamp (supervisor.live_row) — ISO, present on every server row */
  at?: string
  /** FR-2: a TodoWrite row's checklist, structurally (supervisor.
   *  _todo_live_extra) — only the newest TodoWrite row keeps it. Absent on
   *  a backend from before the live-wire fix, which the progress panel
   *  renders as "updating…" rather than as a list. */
  todos?: { content: string; status: string }[]
  /** FR-17: a Codex `turn/plan/updated` snapshot (supervisor._apply_plan) —
   *  present only on a 'plan' row. `plan` is deliberately the same shape as
   *  `todos` above once mapped through progress.tsx's status vocabulary;
   *  kept as its own field so a Codex checklist is never mistaken for a
   *  fabricated Claude TodoWrite call. */
  plan?: { step: string; status: string }[]
  explanation?: string | null
  threadId?: string
  turnId?: string
}

// the canvas exposes its inverse-zoom to CSS; React's CSSProperties has no
// custom-property indexer, so declare the one we use (type-only)
declare module 'react' {
  interface CSSProperties {
    '--invz'?: string
    /** the UNCLAMPED inverse zoom — the hire chips' counter-scale */
    '--invzf'?: string
    /** dot grid radius scaled against zoom */
    '--dot-r'?: string
  }
}
// dev/demo hook (see the launchSpark effect)
declare global {
  interface Window { __spark?: (from: string, to: string) => void }
}

// world-space geometry (px at zoom 1). Cards are SQUARE (design ruling) and never
// change size — the desk chat fades in OVER the card; you zoom to read it.
export const NODE_W = 124, NODE_H = 124
export const USER_W = 124, USER_H = 124   // the eye is a peer square (user ruling)
const SX = 186, SY = 200, PAD = 90
export const Z_MAX = 12       // enough for one desk to FILL the screen (124px card ≥ ~1450px)
// LOD thresholds on zoom
export const Z_MINI = 0.55
export const Z_DESK = 2.1
// dampened spring (underdamped → gentle elastic overshoot)
export const SPRING_K = 170, SPRING_C = 15

export const DRAFT = '__draft__'
export const USER = '@user'   // actor sentinel — never collides with a node named "user"
/** The canvas node a registration's owner is drawn at: the engine names the user's slot holds, listeners,
 *  watches and queue place "user" (a reserved word no agent can have), and the user's card on the canvas
 *  is the switchboard, `USER` (USER 2026-10-21 22:18Z: their lines and watchdogs are drawn from it). */
export const canvasOwner = (owner: string): string => isUserName(owner) ? USER : owner

/** D-234: the hover text of a queued model switch — ONE wording for every
 *  surface that wears the flag (card badge, map/head/tray/jump marks, desk
 *  header), so no surface can drift into claiming the switch happened */
export const queuedSwitchTitle = (n: {
  tier?: string | null
  pending_switch?: { tier: string; by: string } | null
}): string => {
  const p = n.pending_switch
  if (!p) return ''
  const who = p.by === USER ? 'the user' : p.by
  return `model switch QUEUED by ${who}: ${tierLabel(n.tier ?? '?')} → ${tierLabel(p.tier)} applies `
    + 'when the current turn ends — interrupt the turn to apply it now'
}

/** Account rebind queued behind a live turn; the bound account remains the
 * source of truth until the boundary applies this intent. */
export const queuedAccountTitle = (n: {
  account?: string | null
  pending_account?: { account: string; by: string } | null
}): string => {
  const p = n.pending_account
  if (!p) return ''
  const who = p.by === USER ? 'the user' : p.by
  return `account rebind QUEUED by ${who}: ${n.account ?? 'primary'} → ${p.account} applies when the current turn ends`
}
export const EXTERN = '@extern'      // the org-mailbox audience grantor sentinel
export const EXTERN_WEAK = '@extern-weak'  // a weak link to the org mailbox: sends as the org, gets replies to its own mail

/** The acting holder's tooltip (failover, USER 2026-11-25 m872c7d4f0973). */
export const ACTING_HOLDER_TIP = 'Acting holder: no holder of the org mailbox can receive mail now, so new outside mail with no reply reference comes here. The link stays weak.'

/** The org mailbox tile's hover title (@coordinator-opus edge 5, me3ba3bf828a2): who acts as the holder, if anyone. */
export const ORG_INBOX_TITLE = 'the org mailbox — outside mail addressed to this organization'
export function orgInboxTileTitle(acting?: string | null): string {
  return acting ? `${ORG_INBOX_TITLE}\nActing holder: @${acting} (no holder can receive mail now)` : ORG_INBOX_TITLE
}
/** The tile's small line naming the acting holder; null when none acts. */
export function orgInboxActingLine(acting?: string | null): string | null {
  return acting ? `acting: ${acting}` : null
}

/** The org mailbox's lines on the canvas, `[node, class]`: a holder's solid, a weak link's long-dashed
 *  (`aud-line weak`, USER 2026-11-24 m020bbd1926c3), on the same path. */
export function orgInboxLines(inbox?: { holders?: string[]; weak?: string[]; acting?: string | null } | null): [string, string][] {
  return [...(inbox?.holders ?? []).map((h): [string, string] => [h, 'edge aud-line']),
    ...(inbox?.weak ?? []).map((h): [string, string] => [h, 'edge aud-line weak' + (h === inbox?.acting ? ' acting' : '')])]
}

/** Dropping node `id` (of `kind`) on the org mailbox: `null` grants the primary link at once (no holder yet, it already
 *  holds it, or several holders are allowed on an engine without weak links); otherwise ask, offering a weak link
 *  (`weakOk`) when the engine lists them (`weak` is an array), the node is an agent and holds none yet. */
export function inboxDropChoice(inbox: { holders?: string[]; weak?: string[]; multi_holder_enabled?: boolean } | null | undefined,
  id: string, kind?: string): { current: string; multi: boolean; weakOk: boolean } | null {
  const holders = inbox?.holders ?? []
  const multi = inbox?.multi_holder_enabled === true
  const weakOk = Array.isArray(inbox?.weak) && kind !== 'project' && !inbox!.weak!.includes(id)
  if (!holders.length || holders.includes(id) || (multi && !weakOk)) return null
  return { current: holders.join(', '), multi, weakOk }
}
/** What dragging an agent onto the org mailbox does, an App setting (USER 2026-11-25 m3f7018605789, mcc0fb84c475f,
 *  md9ca7ea6df12): `holder` (default) grants the primary audience at once (it moves with one holder allowed, adds one
 *  with several); `ask` asks as before (`inboxDropChoice`); `weak` adds a weak link at once when the mailbox has a
 *  holder. With no holder, each makes the agent the holder. A project always gets the old drop (the question when it would replace the one holder). */
export type InboxDragMode = 'ask' | 'holder' | 'weak'
export const INBOX_DRAG_MODES: readonly InboxDragMode[] = ['ask', 'holder', 'weak']
export type InboxDropAction =
  | { kind: 'grant' }
  | { kind: 'ask'; current: string; multi: boolean; weakOk: boolean }
  | { kind: 'weak' }
  | { kind: 'noop'; why: string }
/** The drop of node `id` (of `kind`) on the org mailbox, decided by the App setting `mode`. */
export function inboxDropAction(inbox: Parameters<typeof inboxDropChoice>[0], id: string, kind: string | undefined,
  mode: InboxDragMode): InboxDropAction {
  const holders = inbox?.holders ?? []
  // a weak link needs a holder to stand beside, an agent, and an engine that knows weak links (`weak` listed)
  if (mode === 'weak' && holders.length && !holders.includes(id) && kind !== 'project' && Array.isArray(inbox?.weak)) {
    return inbox!.weak!.includes(id) ? { kind: 'noop', why: `${id} already has a weak link to the org mailbox` } : { kind: 'weak' }
  }
  // a project keeps the old drop in every mode (it may replace the holder only after the question)
  if (mode === 'holder' && kind !== 'project') return { kind: 'grant' }
  const ask = inboxDropChoice(inbox, id, kind)
  return ask ? { kind: 'ask', ...ask } : { kind: 'grant' }
}
/** What the mailbox tile says while node `id` is dragged over it: what the drop will do. */
export function inboxDropHint(inbox: Parameters<typeof inboxDropChoice>[0], id: string, kind: string | undefined,
  mode: InboxDragMode): string {
  const a = inboxDropAction(inbox, id, kind, mode)
  const holders = inbox?.holders ?? []
  if (a.kind === 'noop') return a.why
  if (a.kind === 'weak') return `Drop: ${id} gets a weak link`
  if (a.kind === 'ask') return `Drop to choose: ${id} ${a.multi ? 'is added as a holder' : `replaces ${a.current}`}${a.weakOk ? ', or gets a weak link' : ''}`
  if (holders.includes(id)) return `${id} already holds the org mailbox`
  if (!holders.length) return `Drop: ${id} becomes the holder`
  return inbox?.multi_holder_enabled === true ? `Drop: ${id} is added as a holder` : `Drop: ${id} becomes the holder, replacing ${holders.join(', ')}`
}
/** Plain-language explanation shown when hovering an audience grant chip. */
export function audienceGrantTooltip(target: string, kind?: string): string {
  if (target === USER) return 'Can message you directly: send you mail and ask you questions'
  if (target === EXTERN && kind === 'project') return 'Receives outside mail sent to the org mailbox in its queue'
  if (target === EXTERN) return 'Can read and answer outside mail sent to the org mailbox'
  if (target === EXTERN_WEAK) return 'Weak link: can send mail as the org; new outside mail goes to the org mailbox\'s holder, and replies to its own mail come back to it'
  const recipient = kind === 'project' ? 'project' : kind === 'agent' ? 'agent' : 'agent or project'
  return `Can message ${recipient} ${target} directly, even though it is outside your normal chain`
}
/** the ledger's own hand — mirrors ledger.SYSTEM. Mail wearing this `from`
 *  was generated by the machine rather than by any agent, which is what the
 *  de-emphasised notice row keys on (user, 2026-08-28). */
export const SYSTEM = '@system'

/** 3.x encoded passive mail in kind; 4.0 keeps its kind and sets notice. */
export const isMailNotice = (m: MailRow): boolean => isNoticeRow(m)

/** D-173's SHORTER-ROW predicate, in one place because three renderings now
 *  key on it: the row class, the suppressed preview line, and the pile below.
 *
 *  ⚠ Passive delivery AND `from`, never either alone. `@system` also sends the user
 *  `kind: "decision"` mail — a Fable limit exhausted, agents halted or whole
 *  subtrees dissolved — and that is the mail they most need to see. Widening
 *  this to "notice OR from @system" would de-emphasise it; widening it to
 *  "any notice" would de-emphasise an AGENT's notice, which in a node mailbox
 *  is the ordinary traffic. This is NOT the read-on-arrival predicate, which
 *  is passive delivery alone and lives server-side. */
export const isSystemNotice = (m: MailRow): boolean =>
  !m._ask && isMailNotice(m) && m.from === SYSTEM

/** Fold each RUN of consecutive system notices into one group, leaving every
 *  other row a group of one (user, 2026-08-28: "if there are multiple
 *  consecutive system notices in a row, collapse them all into a single mail
 *  entry"). Rows in, groups out, order preserved — the caller renders group[0]
 *  as the row and the whole group in the reading pane.
 *
 *  CONSECUTIVE MEANS ADJACENCY IN THE LIST SHOWN, AND NOTHING ELSE. No time
 *  bound: two system notices a day apart with nothing between them are one
 *  entry, because the user described a position ("in a row") and not a
 *  recency, and a time window would make the same two rows fold or not fold
 *  depending on when you looked. ANY row that is not itself a foldable system
 *  notice breaks the run — read or unread, ordinary mail or a @system
 *  DECISION. That is the whole safety property: nothing but a system notice
 *  can ever end up inside a row labelled "N notices".
 *
 *  ⚠ A row still AWAITING delivery is never folded in. `_wait` carries an
 *  unread highlight and, in a node mailbox, a retract button; both are things
 *  to act on, and burying an action inside a summary is the failure this rule
 *  exists to avoid. In the user's own mailbox this clause is quiet by
 *  construction — D-173 lands notices already read — but MailList is the one
 *  mail interface everywhere, and the node and org mailboxes do carry pending
 *  rows.
 *
 *  This is a DISPLAY fold and deliberately nothing else: every entry survives
 *  in the record, `user_inbox` membership still means unread (D-173), and
 *  collapsing at write time would destroy what happened for the sake of how
 *  it looks. */
export const pileNotices = (rows: MailRow[], compatible: (a: MailRow, b: MailRow) => boolean = () => true): MailRow[][] => {
  const out: MailRow[][] = []
  for (const m of rows) {
    const run = out[out.length - 1]
    const foldable = isSystemNotice(m) && !m._wait
    if (run && foldable && isSystemNotice(run[0]!) && !run[0]!._wait && compatible(run[0]!, m)) run.push(m)
    else out.push([m])
  }
  return out
}

export const INBOX = '__orginbox__'  // the org-mailbox panel's layout id
export const INBOX_H = 64
// the eye's fixed world x (see layout()): generous enough that even a very
// wide left subtree (~32 leaf columns) never crosses into negative space
export const EYE_ANCHOR_X = 6000

// The desk's counter-scale, and the reader's text-size dial over it. Keep this
// the ONE definition: the factor used to live both here-ish (cards.tsx) and in
// .desk-inner's transform, which is one equation with no slack —
// 900 × 0.13333 = 120 = NODE_H − 2×inset.
export const DESK_SCALE = 0.13333
export const DESK_DPI_KEY = 'orgtree-desk-dpi'
// device preference (screen-dependent), so localStorage — never the org doc
export const deskDpi = (): number => {
  try {
    const v = parseFloat(localStorage.getItem(DESK_DPI_KEY) || '1')
    return Number.isFinite(v) && v >= 0.5 && v <= 3 ? v : 1
  } catch { return 1 }
}
const deskDpiSubs = new Set<() => void>()
export const setDeskDpi = (v: number) => {
  try { localStorage.setItem(DESK_DPI_KEY, String(v)) } catch { /* private mode */ }
  document.documentElement.style.setProperty('--desk-dpi', String(v))
  for (const fn of [...deskDpiSubs]) fn()
}
/* D-203: the control moved beside the already-live crowd preference, exposing
   that text size only snapshotted its value when the panel opened. This store
   gives both display preferences the same contract: same-tab writes notify
   immediately, and another tab's storage event updates both React state and
   the CSS variable before it renders. */
const subscribeDeskDpi = (fn: () => void): (() => void) => {
  const onStorage = (e: StorageEvent) => {
    if (e.key != null && e.key !== DESK_DPI_KEY) return
    document.documentElement.style.setProperty('--desk-dpi', String(deskDpi()))
    fn()
  }
  deskDpiSubs.add(fn)
  window.addEventListener('storage', onStorage)
  return () => {
    deskDpiSubs.delete(fn)
    window.removeEventListener('storage', onStorage)
  }
}
export const useDeskDpi = (): number =>
  useSyncExternalStore(subscribeDeskDpi, deskDpi)

/* ------------------------------------------- D-198: the crowd-pile toggle
   Collapsing a wide team's ACTIVE agents into one stack is OPT-IN (user
   ruling 2026-08-29). The behaviour it gates is the CROWD pile in
   OrgCanvas — the retired pile is a different thing and is not affected.

   ⚠ APP-WIDE, NOT PER-ORG (user, verbatim: "app wide, not org wide"), so the
   key carries NO slug — unlike `orgtree-pile-<slug>` next door, which stores
   which member fronts a pile and is genuinely per-org. A machine-level
   preference filed under an org key looks fine until you switch org, at
   which point it silently reverts to the default and reads as the app
   forgetting it.

   ⚠ OFF BY CONSTRUCTION, not by a default value written down somewhere. A
   key that was never set reads back as `null`, and `null !== '1'` is false,
   so a fresh install, a private window, a cleared cache and every existing
   user all get the uncollapsed canvas without anything having to migrate.
   There is deliberately no third "unset" state to behave differently. */
export const CROWD_PILE_KEY = 'orgtree-crowd-piles'
export const crowdPilesOn = (): boolean => {
  try { return localStorage.getItem(CROWD_PILE_KEY) === '1' } catch { return false }
}
const crowdSubs = new Set<() => void>()
export const setCrowdPilesOn = (on: boolean): void => {
  try {
    localStorage.setItem(CROWD_PILE_KEY, on ? '1' : '0')
  } catch { /* private mode */ }
  for (const fn of [...crowdSubs]) fn()          // copy: a listener may detach
}
/* useSyncExternalStore's subscribe half. Same-tab writes come through
   setCrowdPilesOn; `storage` fires only in OTHER tabs, and covers them
   because a preference that disagreed between two windows on the same
   machine would not be app-wide. The event is not filtered by key: the
   snapshot is a boolean, so a spurious wake re-reads the same value and
   React bails out of the render. */
const subscribeCrowdPiles = (fn: () => void): (() => void) => {
  crowdSubs.add(fn)
  window.addEventListener('storage', fn)
  return () => { crowdSubs.delete(fn); window.removeEventListener('storage', fn) }
}
export const useCrowdPiles = (): boolean =>
  useSyncExternalStore(subscribeCrowdPiles, crowdPilesOn)

/* --------------------------- hide retired agents (user resumed 2026-09-10)
   OPT-IN and OFF BY CONSTRUCTION, same contract as the crowd toggle above
   (unset localStorage reads null, null !== '1'). When ON, retired agents
   leave the agent views — canvas cards included — and stay reachable only
   through the retired-list token on a parent that has retired subordinates
   and through the switchboard's archived rows for retired top-levels; any
   jump to a hidden retiree reveals it. A DISPLAY preference only: no org
   record changes, and app-wide, not per-org, for the crowd toggle's reason. */
export const HIDE_RETIRED_KEY = 'orgtree-hide-retired'
export const hideRetiredOn = (): boolean => {
  try { return localStorage.getItem(HIDE_RETIRED_KEY) === '1' } catch { return false }
}
const hideRetiredSubs = new Set<() => void>()
export const setHideRetiredOn = (on: boolean): void => {
  try {
    localStorage.setItem(HIDE_RETIRED_KEY, on ? '1' : '0')
  } catch { /* private mode */ }
  for (const fn of [...hideRetiredSubs]) fn()    // copy: a listener may detach
}
const subscribeHideRetired = (fn: () => void): (() => void) => {
  hideRetiredSubs.add(fn)
  window.addEventListener('storage', fn)
  return () => { hideRetiredSubs.delete(fn); window.removeEventListener('storage', fn) }
}
export const useHideRetired = (): boolean =>
  useSyncExternalStore(subscribeHideRetired, hideRetiredOn)

/* --------------------------- show legacy models (user 2026-09-30)
   OFF BY DEFAULT, same localStorage contract as the toggles above. Off, the
   opt-in legacy tiers leave every hire and tier chooser; on, they
   come back marked "legacy". A DISPLAY preference only: agents already on a
   legacy tier show it either way, and the backend accepts it either way.
   ⚠ Surfaces that read `tierHiddenAsLegacy` (through `codexTierOffer` or
   directly) must call `useShowLegacyModels()` so a flip re-renders them. */
export const SHOW_LEGACY_MODELS_KEY = 'orgtree-show-legacy-models'
export const showLegacyModelsOn = (): boolean => {
  try { return localStorage.getItem(SHOW_LEGACY_MODELS_KEY) === '1' } catch { return false }
}
export const setShowLegacyModelsOn = (on: boolean): void => {
  try {
    localStorage.setItem(SHOW_LEGACY_MODELS_KEY, on ? '1' : '0')
  } catch { /* private mode */ }
  for (const fn of [...showLegacySubs]) fn()
}
const subscribeShowLegacy = (fn: () => void): (() => void) => {
  showLegacySubs.add(fn)
  window.addEventListener('storage', fn)
  return () => { showLegacySubs.delete(fn); window.removeEventListener('storage', fn) }
}
const showLegacySnapshot = (): string =>
  (showLegacyModelsOn() ? '1' : '0') + ':' + succeededLegacyKey() + ':' + catalogRevision
export const useShowLegacyModels = (): boolean =>
  useSyncExternalStore(subscribeShowLegacy, showLegacySnapshot).startsWith('1')
/** Is this tier kept out of choosers as legacy? Hard-legacy tiers (e.g.
 *  gpt-reserve) always; opt-in legacy tiers unless "show legacy models" is on. */
export const tierHiddenAsLegacy = (tier: string): boolean =>
  LEGACY_CODEX_TIERS.includes(tier) || catalogHardLegacy.has(tier) || optInLegacyHidden(tier)
/** only the opt-in half: an opt-in legacy tier while the toggle is off */
export const optInLegacyHidden = (tier: string): boolean =>
  isOptInLegacy(tier) && !showLegacyModelsOn()
/** the " · legacy" mark a chooser appends to an opt-in legacy tier's label */
export const legacyMark = (tier: string): string =>
  isOptInLegacy(tier) ? ' · legacy' : ''

// App-wide agent action buttons: off unless explicitly enabled.
export const AGENT_SHORTCUTS_KEY = 'orgtree-agent-shortcuts'
export const agentShortcutsOn = (): boolean => {
  try { return localStorage.getItem(AGENT_SHORTCUTS_KEY) === '1' } catch { return false }
}
const agentShortcutsSubs = new Set<() => void>()
export const setAgentShortcutsOn = (on: boolean): void => {
  try {
    localStorage.setItem(AGENT_SHORTCUTS_KEY, on ? '1' : '0')
  } catch { /* private mode */ }
  for (const fn of [...agentShortcutsSubs]) fn()    // copy: a listener may detach
}
const subscribeAgentShortcuts = (fn: () => void): (() => void) => {
  agentShortcutsSubs.add(fn)
  window.addEventListener('storage', fn)
  return () => { agentShortcutsSubs.delete(fn); window.removeEventListener('storage', fn) }
}
export const useAgentShortcuts = (): boolean =>
  useSyncExternalStore(subscribeAgentShortcuts, agentShortcutsOn)

// Pinned-panel edge snapping (user 2026-09-30: "make pinned window snapping
// an optional toggle in display"): on unless explicitly turned off. Read at
// the moment of each drag/resize gesture (pins.tsx, modalpin.tsx), so a
// change applies to the very next gesture in every window.
export const PIN_SNAP_KEY = 'orgtree-pin-snap'
export const pinSnapOn = (): boolean => {
  try { return localStorage.getItem(PIN_SNAP_KEY) !== '0' } catch { return true }
}
const pinSnapSubs = new Set<() => void>()
export const setPinSnapOn = (on: boolean): void => {
  try {
    localStorage.setItem(PIN_SNAP_KEY, on ? '1' : '0')
  } catch { /* private mode */ }
  for (const fn of [...pinSnapSubs]) fn()    // copy: a listener may detach
}
const subscribePinSnap = (fn: () => void): (() => void) => {
  pinSnapSubs.add(fn)
  window.addEventListener('storage', fn)
  return () => { pinSnapSubs.delete(fn); window.removeEventListener('storage', fn) }
}
export const usePinSnap = (): boolean =>
  useSyncExternalStore(subscribePinSnap, pinSnapOn)

// Desk jump-card collapse (user 2026-10-01): with MORE than DESK_JUMP_FOLD_LIMIT
// cards the desk footer folds them behind one counted button. On unless
// explicitly turned off, same contract as the pin-snap toggle above.
export const DESK_JUMP_FOLD_LIMIT = 16
export const JUMP_FOLD_KEY = 'orgtree-jump-fold'
export const jumpFoldOn = (): boolean => {
  try { return localStorage.getItem(JUMP_FOLD_KEY) !== '0' } catch { return true }
}
const jumpFoldSubs = new Set<() => void>()
export const setJumpFoldOn = (on: boolean): void => {
  try {
    localStorage.setItem(JUMP_FOLD_KEY, on ? '1' : '0')
  } catch { /* private mode */ }
  for (const fn of [...jumpFoldSubs]) fn()    // copy: a listener may detach
}
const subscribeJumpFold = (fn: () => void): (() => void) => {
  jumpFoldSubs.add(fn)
  window.addEventListener('storage', fn)
  return () => { jumpFoldSubs.delete(fn); window.removeEventListener('storage', fn) }
}
export const useJumpFold = (): boolean =>
  useSyncExternalStore(subscribeJumpFold, jumpFoldOn)

/* ------------------------------------------- the startup view (D-228)
   What the canvas shows the moment an org OPENS, and whether it glides there.
   Two settings, because they answer two different questions:

     `orgtree-start-view`   'org' | 'switchboard' | 'remember'   (unset ⇒ 'org')
     `orgtree-start-zoom`   '1' | '0'                             (unset ⇒ on)

   ⚠ APP-WIDE (no slug in either key), for the same reason as the crowd
   toggle above: where you like an org to open is a habit of yours, not a
   property of one org. The REMEMBERED CAMERA is the exception and carries
   the slug — `orgtree-view-<slug>` — because a position is only meaningful
   in the org it was taken in.

   The zoom toggle is read only by the 'org' and 'switchboard' modes.
   'remember' ignores it: a restored camera never glides (the whole point is
   to be back where you were, instantly), and a brand-new org — one this
   browser has no camera for — plays the intro ONCE regardless, since there
   is nothing to restore and the glide is how the org introduces itself.

   Defaults are BY ABSENCE, as with the crowd key: a never-set view key reads
   as 'org' and a never-set zoom key reads as on, so every existing user keeps
   exactly the behaviour they had before these settings existed. */
export type StartView = 'org' | 'switchboard' | 'remember'
export const START_VIEW_KEY = 'orgtree-start-view'
export const START_ZOOM_KEY = 'orgtree-start-zoom'
export const startView = (): StartView => {
  try {
    const v = localStorage.getItem(START_VIEW_KEY)
    return v === 'switchboard' || v === 'remember' ? v : 'org'
  } catch { return 'org' }
}
export const startZoomOn = (): boolean => {
  try { return localStorage.getItem(START_ZOOM_KEY) !== '0' } catch { return true }
}
const startSubs = new Set<() => void>()
const notifyStart = () => { for (const fn of [...startSubs]) fn() }
export const setStartView = (v: StartView): void => {
  try { localStorage.setItem(START_VIEW_KEY, v) } catch { /* private mode */ }
  notifyStart()
}
export const setStartZoomOn = (on: boolean): void => {
  try { localStorage.setItem(START_ZOOM_KEY, on ? '1' : '0') } catch { /* private mode */ }
  notifyStart()
}
// same subscribe contract as the crowd toggle: same-tab writes notify here,
// another tab's write arrives as a `storage` event. Both snapshots are
// primitives, so a wake that changes nothing is a render React bails out of.
const subscribeStart = (fn: () => void): (() => void) => {
  startSubs.add(fn)
  window.addEventListener('storage', fn)
  return () => { startSubs.delete(fn); window.removeEventListener('storage', fn) }
}
export const useStartView = (): StartView =>
  useSyncExternalStore(subscribeStart, startView)
export const useStartZoom = (): boolean =>
  useSyncExternalStore(subscribeStart, startZoomOn)

/** the camera this browser last had on `slug`, or null if it never had one
 *  (a new org, a cleared cache, a hand-edited value — all the same answer) */
export const savedView = (slug: string): View | null => {
  try {
    const raw = localStorage.getItem('orgtree-view-' + slug)
    if (!raw) return null
    const v = JSON.parse(raw) as Partial<View> | null
    if (!v || typeof v.x !== 'number' || typeof v.y !== 'number'
      || typeof v.z !== 'number') return null
    if (![v.x, v.y, v.z].every(Number.isFinite) || v.z <= 0) return null
    return { x: v.x, y: v.y, z: v.z }
  } catch { return null }
}
export const saveView = (slug: string, v: View): void => {
  try {
    localStorage.setItem('orgtree-view-' + slug,
      JSON.stringify({ x: v.x, y: v.y, z: v.z }))
  } catch { /* private mode */ }
}

export function withDraftTree(tree: TreePayload, draft: DraftState | null, position: NewHirePosition = 'end'): CanvasNode {
  const draftNode = (): CanvasNode => ({
    id: DRAFT, title: '', tier: draft!.tier, state: 'draft', children: [],
    seat: 0, grant: 0, free: 0, ...(draft!.project ? { kind: 'project' as const } : {}),
  })
  // a side-hire draft (F-03) sits ADJACENT to its anchor sibling, so the form
  // previews the ordering the hire will pin; an insert-superior draft (FR-25)
  // WRAPS its anchor — the draft takes the anchor's slot and the anchor hangs
  // beneath it, previewing the exact post-splice shape without touching the
  // real structure; a plain draft follows the app's creation-position choice.
  const place = (kids: CanvasNode[]): CanvasNode[] => {
    const a = draft!.above
    if (a) {
      const i = kids.findIndex((k) => k.id === a.anchor)
      if (i < 0) return [...kids, draftNode()]
      const d = draftNode()
      d.children = [kids[i]!]
      return [...kids.slice(0, i), d, ...kids.slice(i + 1)]
    }
    const b = draft!.beside
    const i = b ? kids.findIndex((k) => k.id === b.anchor) : -1
    if (i < 0) {
      if (b || position === 'end') return [...kids, draftNode()]
      const live = kids.filter(k => k.state === 'live')
      const next = live[newHireIndex(live.length, position)]
      const at = next ? kids.indexOf(next) : kids.length
      return [...kids.slice(0, at), draftNode(), ...kids.slice(at)]
    }
    const at = b!.side === 'right' ? i + 1 : i     // nUIA: i ≥ 0 ⇒ b matched
    return [...kids.slice(0, at), draftNode(), ...kids.slice(at)]
  }
  if (!draft) {
    return {
      id: USER, title: 'you', tier: null, state: 'user',
      hidden_retired_children: tree.foreground?.hidden_retired_roots,
      children: tree.roots as CanvasNode[],
    }
  }
  const mk = (n: TreeNode): CanvasNode => {
    const mapped = n.children.map(mk)
    const kids = draft.parent === n.id ? place(mapped) : mapped
    const same = kids.length === n.children.length && kids.every((c, i) => c === n.children[i])
    return same ? (n as CanvasNode) : { ...n, children: kids }
  }
  return {
    id: USER, title: 'you', tier: null, state: 'user',
    hidden_retired_children: tree.foreground?.hidden_retired_roots,
    children: draft.parent === null
      ? place(tree.roots.map(mk)) : tree.roots.map(mk),
  }
}

/** A hand re-parent the server has not confirmed yet: node id → the parent it
 *  was dropped on (`null` = a top-level root, under you). The canvas shows it
 *  at once instead of waiting ~a second for the op and the tree read after it
 *  (user 2026-09-30: "should be nearly instant"); a refused op deletes the
 *  entry and the card glides back. */
export type PendingMoves = ReadonlyMap<string, string | null>

/** `tree` with every pending move applied, in order: the node leaves its
 *  current parent and joins its new siblings at max(live sibling order) + 1,
 *  subtree and all. A move
 *  the tree cannot honour — an unknown node or parent, or a parent inside the
 *  node's own subtree — is skipped, so no card is ever lost. The input tree is
 *  never mutated; untouched branches keep their object identity. */
export function withPendingMoves(tree: TreePayload, moves: PendingMoves): TreePayload {
  if (!moves.size) return tree
  let roots = tree.roots
  for (const [id, parent] of moves) {
    const find = (kids: TreeNode[], want: string): TreeNode | null => {
      for (const k of kids) {
        if (k.id === want) return k
        const hit = find(k.children, want)
        if (hit) return hit
      }
      return null
    }
    const node = find(roots, id)
    if (!node || node.state !== 'live' || parent === id) continue
    if (parent !== null && (!find(roots, parent) || find(node.children, parent))) continue
    const destination = parent === null ? roots : find(roots, parent)!.children
    // Rust move_node leaves same-parent moves unchanged and assigns every
    // real move a fresh order after the destination's live siblings.
    if (destination.some(k => k.id === id)) continue
    let maxOrder: number | undefined
    for (const k of destination) if (k.state === 'live')
      maxOrder = maxOrder === undefined ? k.ui_order : Math.max(maxOrder, k.ui_order)
    const order = (maxOrder ?? 0) + 1
    const moved = { ...node, parent, ui_order: order, sibling_order: order }
    const without = (kids: TreeNode[]): TreeNode[] => {
      if (kids.some((k) => k.id === id)) return kids.filter((k) => k.id !== id)
      let changed = false
      const out = kids.map((k) => {
        const c = without(k.children)
        if (c === k.children) return k
        changed = true
        return { ...k, children: c }
      })
      return changed ? out : kids
    }
    const insert = (kids: TreeNode[]): TreeNode[] => {
      const before = kids.findIndex((k) => siblingOrder(moved, k) < 0)
      const at = before < 0 ? kids.length : before
      return [...kids.slice(0, at), moved, ...kids.slice(at)]
    }
    const into = (kids: TreeNode[]): TreeNode[] => kids.map((k) => k.id === parent
      ? { ...k, children: insert(k.children) }
      : (find(k.children, parent!) ? { ...k, children: into(k.children) } : k))
    roots = without(roots)
    roots = parent === null ? insert(roots) : into(roots)
  }
  return roots === tree.roots ? tree : { ...tree, roots }
}

/** Every node's parent as the tree states it (`null` for a root). */
export function treeParents(tree: TreePayload): Map<string, string | null> {
  const out = new Map<string, string | null>()
  const walk = (n: TreeNode, parent: string | null) => {
    out.set(n.id, parent)
    n.children.forEach((c) => walk(c, n.id))
  }
  tree.roots.forEach((r) => walk(r, null))
  return out
}

/** Print a credit quantity. Seats are FRACTIONAL below $1/M (user ruling
 *  2026-09-03 — a $0.20 model seats at 0.2, a `:free` one at the 0.1 floor),
 *  so a holding can be 5.2 and a sum of two of them can be
 *  5.300000000000001 in float64. The server quantises to the same 0.01 grid
 *  (`ledger._q`); this is the display half — two decimals at most, trailing
 *  zeros dropped, so a whole number still reads `5` and never `5.00`. */
export const fmtCredits = (n: number): string =>
  String(Math.round(n * 100) / 100)

/** the org's px-per-credit scale — ONE formula for the canvas bars and the
 *  credit-ask card (user ruling 2026-08-05: the ask bar must look identical
 *  to the agent's existing bar, same scale included) */
export function orgPxc(tree: TreePayload): number {
  const holds = creditSegments(tree.roots, n => n.state === 'live')
    .map((n) => n.seat + n.grant)
  if (!holds.length) return NODE_H / 10
  if (holds.length === 1) return NODE_H / holds[0]!
  const avg = holds.reduce((a, b) => a + b, 0) / holds.length
  const max = Math.max(...holds)
  return Math.min((NODE_H * 1.25) / avg, (NODE_H * 1.6) / max)
}

const flattenedNode = new WeakMap<CanvasNode, { parent: string | null; out: CanvasNode }>()
export function flatten(root: CanvasNode, _seats: Record<string, number>): Map<string, CanvasNode> {
  const map = new Map<string, CanvasNode>()
  const walk = (n: CanvasNode, parent: string | null) => {
    const prev = flattenedNode.get(n)
    const out = prev && prev.parent === parent ? prev.out : { ...n, parent }
    if (!prev || prev.out !== out) flattenedNode.set(n, { parent, out })
    map.set(n.id, out)
    // NO lineage pseudo-cards (D-120, final form). The org axis and the
    // pseudo-card path must carry DISJOINT id sets — same id from both lets
    // sibling order decide which card wins, silently — and after the ruling's
    // predicate settled on "hide iff successor AND archived", the axis
    // carries every non-archived generation (live and unrecoverable alike)
    // while archived ones were always skipped here. Nothing qualifies: the
    // synthesis that used to sit here is dead by construction, and dead
    // rendering paths get deleted, not fenced. `isBearerOf` and its gates
    // remain in the types for the tether/position plumbing until a full
    // sweep retires them — with no producer they never fire.
    n.children.forEach((c) => walk(c, n.id))
  }
  walk(root, null)
  return map
}

/* --------------------------- org-chart arrangement (user 2026-09-30)
   ROW is the default and today's tree; CIRCULAR puts the eye at the centre and
   each depth on a further outward ring. App-wide like the toggles above:
   one localStorage value, every org and window. Unset reads as row. */
export type ChartLayout = 'row' | 'circular'
export const CHART_LAYOUT_KEY = 'orgtree-chart-layout'
export const chartLayoutOf = (): ChartLayout => {
  try { return localStorage.getItem(CHART_LAYOUT_KEY) === 'circular' ? 'circular' : 'row' } catch { return 'row' }
}
const chartLayoutSubs = new Set<() => void>()
export const setChartLayout = (mode: ChartLayout): void => {
  try { localStorage.setItem(CHART_LAYOUT_KEY, mode) } catch { /* private mode */ }
  for (const fn of [...chartLayoutSubs]) fn()
}
const subscribeChartLayout = (fn: () => void): (() => void) => {
  chartLayoutSubs.add(fn)
  window.addEventListener('storage', fn)
  return () => { chartLayoutSubs.delete(fn); window.removeEventListener('storage', fn) }
}
export const useChartLayout = (): ChartLayout =>
  useSyncExternalStore(subscribeChartLayout, chartLayoutOf)

// 190px chord clears two 124px squares even on the diagonal (124·√2 ≈ 175)
const RING_PITCH = 190, RING_STEP = 230, RING_FIRST = 260

/** Sibling ids in the order their neighbour lines join them: the ring deals a
 *  wedge out in angular order, so ring siblings keep that order; a row reads
 *  left to right. */
export function peerOrder(ids: string[], target: Map<string, Pt>, circular: boolean): string[] {
  return circular ? ids : [...ids].sort((p, q) => (target.get(p)?.x ?? 0) - (target.get(q)?.x ?? 0))
}

/** The presented tab's count: the project's own documents and those of every
 *  node under it, as its gallery lists them (http/docs.rs project_members;
 *  user 2026-10-17 20:07:52Z, docket point 8). */
export function subtreeDocCount(node: CanvasNode): number {
  const own = node.documents_count ?? node.documents?.length ?? 0
  return own + (node.children ?? []).reduce((sum, c) => sum + subtreeDocCount(c), 0)
}

/** A project's presentation chips (user 2026-10-17 22:47:29Z): its own
 *  documents and every node's below it, newest first, from the tree payload. */
export function subtreeDocs(node: CanvasNode): NonNullable<CanvasNode['documents']> {
  const all: NonNullable<CanvasNode['documents']> = []
  const walk = (n: CanvasNode) => {
    all.push(...(n.documents ?? []))
    for (const c of n.children ?? []) walk(c)
  }
  walk(node)
  return all.sort((a, b) => Date.parse(b.at) - Date.parse(a.at))
}

/** A desk's UP jump cards (user 2026-10-17 22:13Z, "projects are
 *  passthrough"): its nearest agent superior and every project between them,
 *  read top-down — the superior first, then the projects outermost to
 *  innermost. An agent directly under an agent gets its one card. */
export function upJumpTargets(node: Pick<CanvasNode, 'parent'>, map: Map<string, CanvasNode>): CanvasNode[] {
  const chain: CanvasNode[] = []
  const seen = new Set<string>()
  let id = node.parent
  while (id && map.has(id) && !seen.has(id)) {
    seen.add(id)
    const p = map.get(id)!
    chain.push(p)
    if (p.kind !== 'project') break
    id = p.parent
  }
  return chain.reverse()
}

/** A desk's DOWN jump membership through projects: each report, and for a
 *  live project also its direct members, recursing through nested live
 *  projects, in tree order (user 2026-10-17 22:13Z). Retired members are
 *  included: the desk splits the list into live cards and its retired
 *  controls, so a retired member inside a project stays reachable. Drafts and
 *  bearer layers are not members. */
export function downJumpTargets(reports: CanvasNode[]): CanvasNode[] {
  const out: CanvasNode[] = []
  for (const c of reports) {
    if (c.state === 'draft' || c.isBearerOf) continue
    out.push(c)
    if (c.kind === 'project' && c.state === 'live') out.push(...downJumpTargets(c.children ?? []))
  }
  return out
}

/** Structural reporting crosses projects, but never skips an archived agent.
 * Lifecycle filtering belongs to the action, not to reporting/top-level rights. */
export function agentSuperior(node: Pick<CanvasNode, 'parent'>, map: Map<string, CanvasNode>): CanvasNode | undefined {
  return upJumpTargets(node, map).find(n => n.kind !== 'project' && n.id !== USER)
}

/** The next agents below a node, in placement order; project containers remain
 * in the tree but are never recipients of an agent-only supervisory action. */
export function effectiveReports(children: CanvasNode[]): CanvasNode[] {
  return downJumpTargets(children).filter(n => n.kind !== 'project' && n.id !== USER)
}

/** Both root conventions (null in payloads and USER in the canvas) are valid.
 * An incomplete/cyclic ancestry is not evidence of top-level rights. */
export function isTopLevel(node: Pick<CanvasNode, 'parent'>, map: Map<string, CanvasNode>): boolean {
  if (node.parent == null || node.parent === USER) return true
  const chain = upJumpTargets(node, map)
  if (chain.some(n => n.kind !== 'project' && n.id !== USER)) return false
  const outer = chain[0]
  return !!outer && (outer.id === USER || outer.parent == null || outer.parent === USER)
}

/** The neighbour lines along siblings already in peer order: consecutive
 *  AGENTS only. A project node gets no line of its own; agents on either side
 *  of one (or of a run of them) are joined straight past it (user 2026-10-17
 *  21:23Z). */
export function peerLinkPairs(ordered: string[], isProject: (id: string) => boolean): [string, string][] {
  const agents = ordered.filter((id) => !isProject(id))
  const out: [string, string][] = []
  for (let i = 0; i + 1 < agents.length; i++) out.push([agents[i]!, agents[i + 1]!])
  return out
}

/** A fair-queue watcher's line: from the dog's owner to the project whose
 *  mailbox it serves (user 2026-10-17 22:48Z). */
export interface FairQueueLink { key: string; owner: string; project: string; paused: boolean }

/** One line per armed or paused fair_queue dog whose project is on the canvas
 *  (its target is the project's name; a rename moves it). Exited and spent
 *  dogs serve nobody and draw nothing. */
export function fairQueueLinks(dogs: Watchdog[], isProject: (name: string) => boolean, live?: ListenerLive): FairQueueLink[] {
  const out: FairQueueLink[] = []
  for (const w of dogs) {
    // the user's place in the queue is drawn from the switchboard (owner "user", see `canvasOwner`)
    if (w.kind !== 'fair_queue' || w.spent || (w.state !== 'armed' && w.state !== 'paused') || (live && !live(w))) continue
    const project = w.target.replace(/^@/, '')
    if (!isProject(project)) continue
    out.push({ key: 'fq:' + w.id, owner: w.owner, project, paused: w.state === 'paused' })
  }
  return out
}

// Ring view hire-coworker rule (coordinator ruling 2026-09-30): a button means
// "put the new agent in the gap between this agent and its ring neighbour on the
// side the arrow points to", judged on screen BEFORE the hire. `sibs` are the
// anchor's visible siblings in ring order. Each of the two gaps (before / after
// the anchor) points from the anchor toward the sibling on that side; the
// first and last sibling have an OPEN end instead (an arc's end, or the edge of
// a team's wedge, where the other end of the list is NOT the screen
// neighbour), which points along the ring past the anchor. The gap pointing
// closest to the arrow wins (so at the extremes, where both sit on one side or
// straight above and below, the nearer-pointing one is used); a tie keeps the
// button's own order. Returns the order the hire pins (left = before, right =
// after). Row layout returns the side unchanged.
export function ringInsertSide(side: 'left' | 'right', anchorId: string, sibs: string[],
  target: Map<string, Pt>, circular: boolean): 'left' | 'right' {
  const i = sibs.indexOf(anchorId), a = target.get(anchorId), eye = target.get(USER)
  if (!circular || i < 0 || !a || !eye) return side
  const want = side === 'left' ? -1 : 1
  // x part of the unit direction from the anchor into the gap, signed toward the arrow
  const fit = (id: string | undefined, step: 1 | -1): number => {
    const p = id === undefined ? undefined : target.get(id)
    if (p) {
      const dx = p.x - a.x, dy = p.y - a.y, len = Math.hypot(dx, dy)
      if (len > 1e-9) return want * dx / len
    }
    // the ring runs counter-clockwise on screen, so "after" heads along (uy, -ux)
    const ux = a.x - eye.x, uy = a.y - eye.y, len = Math.hypot(ux, uy)
    return len < 1e-9 ? 0 : want * step * uy / len
  }
  const before = fit(sibs[i - 1], -1), after = fit(sibs[i + 1], 1)
  if (Math.abs(before - after) < 1e-9) return side
  return before > after ? 'left' : 'right'
}

/** One ring per depth, with capacity-based radii and ordered collision-safe
 * spring relaxation. Linear work per bounded relaxation step. Returns card
 * top-lefts like row layout, with the eye anchored at its usual world x.
 * Every card gets an arc slot for its own footprint (user 2026-10-20 09:08Z):
 * a project bunch widens only its own slot, so the cards beside it keep the
 * dense pitch and the ring stays arc-based instead of spreading evenly. A ring
 * of one card size keeps the exact equal-step arithmetic. */
export function layoutCircular(root: CanvasNode, hidden: Map<string, string> = new Map(),
  footprints?: ReadonlyMap<string, { width: number; height: number }>): Map<string, Pt> {
  // Drawn MIRRORED (x = cx − r·cos): the ring runs counter-clockwise from the
  // top on screen, so the arc and the bottom of a full ring read left to right
  // in sibling order, like the row layout (user 2026-10-01: switching between
  // circle and row must not mirror the agents).
  const out = new Map<string, Pt>()
  const cx = EYE_ANCHOR_X + NODE_W / 2
  out.set(root.id, { x: EYE_ANCHOR_X, y: -NODE_H / 2 })
  // The eye has no radial angle: its own reports keep the bottom-centred arc.
  // First seed each arc under its parent with collision-safe angles. Then
  // relax every depth together: crowded child arcs can push their parents
  // apart too, instead of permanently drifting away from them.
  const rings: (SpringRing & { nodes: CanvasNode[]; radius: number })[] = []
  let level = [{ node: root, angle: Math.PI / 2 }], radius = 0, previousDiameter = NODE_W
  while (level.length) {
    const groups = level.map((p, parent) => ({ parent, angle: p.angle, kids: p.node.children.filter(c => !hidden.has(c.id)) }))
      .filter(g => g.kids.length > 0)
    const count = groups.reduce((sum, g) => sum + g.kids.length, 0)
    if (!count) break
    // Circumscribed diameter per card: a bunch's whole block, else one card.
    const diameters = groups.map(g => g.kids.map(n => {
      const f = footprints?.get(n.id)
      return f ? Math.max(NODE_W, Math.hypot(f.width, f.height)) : NODE_W
    }))
    let narrowest = Infinity, diameter = NODE_W
    for (const ds of diameters) for (const d of ds) {
      narrowest = Math.min(narrowest, d)
      diameter = Math.max(diameter, d)
    }
    // Radial room still clears this ring's widest card and the previous one's.
    const spacing = Math.max(RING_STEP, (diameter + previousDiameter) / 2 + 76)
    radius = radius === 0 ? Math.max(RING_FIRST, spacing) : radius + spacing
    previousDiameter = diameter
    const arc = (d: number, r: number) => 2 * Math.asin(Math.min(1, Math.max(RING_PITCH, d + 60) / (2 * r)))
    // Slot widths count in steps of the narrowest card, so one bunch never
    // spreads its ordinary neighbours to its own pitch.
    const slots = (r: number, unit: number) => diameters.map(ds => ds.map(d => d === narrowest ? 1 : arc(d, r) / unit))
    let step = arc(narrowest, radius), widths = slots(radius, step)
    let sizes = widths.map(ws => ws.reduce((sum, w) => sum + w, 0))
    // A full level closes the ring, increasing the radius only as needed:
    // one card size spreads equally; mixed slots grow until they just fit.
    if (sizes.reduce((sum, n) => sum + n, 0) * step >= 2 * Math.PI) {
      if (narrowest === diameter) {
        step = 2 * Math.PI / count
        radius = Math.max(radius, Math.max(RING_PITCH, diameter + 60) / (2 * Math.sin(step / 2)))
      } else {
        const total = (r: number) => diameters.reduce((sum, ds) => ds.reduce((s, d) => s + arc(d, r), sum), 0)
        let low = radius, high = radius * 2
        while (total(high) > 2 * Math.PI) high *= 2
        for (let k = 0; k < 60; k++) {
          const mid = (low + high) / 2
          if (total(mid) > 2 * Math.PI) low = mid
          else high = mid
        }
        radius = high
        step = arc(narrowest, radius)
        widths = slots(radius, step)
        sizes = widths.map(ws => ws.reduce((sum, w) => sum + w, 0))
      }
    }
    const centres = ringArcCentres(groups.map(g => g.angle), sizes, step)
    level = []
    const parents: number[] = [], cardWidths: number[] = []
    for (let g = 0; g < groups.length; g++) {
      const kids = groups[g]!.kids, ws = widths[g]!
      let before = 0
      for (let i = 0; i < kids.length; i++) {
        const angle = centres[g]! + (before + ws[i]! / 2 - sizes[g]! / 2) * step, node = kids[i]!
        before += ws[i]!
        level.push({ node, angle })
        cardWidths.push(ws[i]!)
        parents.push(rings.length ? groups[g]!.parent : -1)
      }
    }
    rings.push({ angles: level.map(p => p.angle), nodes: level.map(p => p.node), parents, step, radius, widths: cardWidths })
  }
  const settled = settleRingSprings(rings)
  rings.forEach((ring, depth) => ring.nodes.forEach((node, i) => {
    const angle = settled[depth]![i]!
    out.set(node.id, { x: cx - ring.radius * Math.cos(angle) - NODE_W / 2,
      y: ring.radius * Math.sin(angle) - NODE_H / 2 })
  }))
  return out
}

export function layout(root: CanvasNode, hidden: Map<string, string> = new Map(), mode: ChartLayout = 'row',
  bunch = true, source?: ReadonlyMap<string, CanvasNode>, hideRetired = false): Map<string, Pt> {
  const groups = bunch ? projectBunches(root, hidden, source, hideRetired) : new Map()
  if (groups.size) {
    const contracted = contractBunches(root, groups)
    const positions = mode === 'circular' ? layoutCircular(contracted, hidden, groups)
      : layoutBunchRows(contracted, hidden, groups)
    const eye = positions.get(USER)
    if (eye && mode === 'row') {
      const dx = EYE_ANCHOR_X - eye.x, dy = PAD - eye.y
      for (const p of positions.values()) { p.x += dx; p.y += dy }
    }
    return expandBunches(positions, groups)
  }
  if (mode === 'circular') return layoutCircular(root, hidden)
  // `hidden`: piled-away retirees (and their subtrees) — they take NO layout
  // space; their positions are assigned afterwards onto their pile's front
  const pos = new Map<string, Pt>()
  const vis = (n: CanvasNode) => !hidden.has(n.id)
  const width = (n: CanvasNode): number => {
    const kids = n.children.filter(vis)
    return kids.length ? kids.reduce((a, c) => a + width(c), 0) : 1
  }
  const place = (n: CanvasNode, x0: number, depth: number) => {
    let cx = x0
    const kids = n.children.filter(vis)
    kids.forEach((c) => { place(c, cx, depth + 1); cx += width(c) })
    const x = kids.length
      ? (pos.get(kids[0]!.id)!.x + pos.get(kids[kids.length - 1]!.id)!.x) / 2 // nUIA: kids.length checked on this branch
      : x0
    pos.set(n.id, { x, y: depth })
  }
  place(root, 0, 0)
  const out = new Map<string, Pt>()
  for (const [id, p] of pos) out.set(id, { x: p.x * SX + PAD, y: p.y * SY + PAD })
  // The EYE is the page's anchor (user ruling): its world position is a
  // CONSTANT, independent of tree shape — otherwise the coordinate space
  // hangs off the tree's left extent and the eye shifts between orgs (and on
  // every hire that widens the tree).
  const eye = out.get(USER)
  if (eye) {
    const dx = EYE_ANCHOR_X - eye.x, dy = PAD - eye.y
    for (const p of out.values()) { p.x += dx; p.y += dy }
  }
  return out
}

/** FR-18: watchdog satellite cards — the user's own sizing ("1/4 to 1/8 the
 *  area" of a 124x124 node). Shrunk from an initial 60x36 (user bug
 *  2026-08-12: read as "too magnified" against the rest of the canvas, and
 *  the name had too little room inside it) to a size closer to the 1/8 end;
 *  name + state glyph is all that fits, the click-through panel carries the
 *  detail. */
export const DOG_W = 50, DOG_H = 26
/** The room the root's "N retired" badge takes under the eye card (its height and the gap below it): the user's
 *  watchdog chips start below it, so the two never overlap (USER 2026-10-21 22:34Z). */
export const ROOT_BADGE_H = 22

export function sizeOf(id: string): { w: number; h: number } {
  if (id === USER) return { w: USER_W, h: USER_H }
  if (id === INBOX) return { w: USER_W, h: INBOX_H }
  if (id.startsWith('dog:')) return { w: DOG_W, h: DOG_H }
  // a hub thread's chip under the org mailbox tile is built like a watchdog chip; its fold like a watchdog group
  if (id.startsWith(THREAD_CHIP)) return { w: id === THREAD_FOLD ? THREAD_FOLD_W : DOG_W, h: DOG_H }
  // a feed's chip (4.14.0; K32) is built and folded as a thread's
  if (id.startsWith(FEED_CHIP)) return { w: id === FEED_FOLD ? THREAD_FOLD_W : DOG_W, h: DOG_H }
  return { w: NODE_W, h: NODE_H }
}

/** The room the thread chips take UNDER the org mailbox tile (canvaslayout.ts places them): rows of three like an
 *  owner's watchdog chips, 8 px under the tile, 4 px apart. `count` chips, or the one fold chip past the limit. */
export const THREAD_ROW = 3, THREAD_GAP_X = 6, THREAD_GAP_Y = 4, THREAD_DROP = 8
export function threadChipsHeight(count: number): number {
  if (count <= 0) return 0
  const rows = count > THREAD_CHIP_LIMIT ? 1 : Math.ceil(count / THREAD_ROW)
  return THREAD_DROP + rows * DOG_H + (rows - 1) * THREAD_GAP_Y
}
/** Where each thread chip goes under the tile at `p` (top-left): `ids` in chip order, or the fold's one id. */
export function placeThreadChips(p: Pt, ids: readonly string[]): Map<string, Pt> {
  return placeTileChips(p, ids)
}

/** THE CHIPS UNDER THE ORG MAILBOX TILE in their rows (4.14.0, K32): the thread chips, then the feed chips, three to
 *  a row, each row centred under the tile; a fold ("N threads", "N feeds") takes a row of its own. With threads
 *  alone this is the thread chips' old layout exactly. */
function tileChipRows(ids: readonly string[]): string[][] {
  const rows: string[][] = []
  let row: string[] = []
  for (const id of ids) {
    if (id === THREAD_FOLD || id === FEED_FOLD) {
      if (row.length) rows.push(row)
      rows.push([id])
      row = []
      continue
    }
    row.push(id)
    if (row.length === THREAD_ROW) { rows.push(row); row = [] }
  }
  if (row.length) rows.push(row)
  return rows
}
export function placeTileChips(p: Pt, ids: readonly string[]): Map<string, Pt> {
  const out = new Map<string, Pt>()
  tileChipRows(ids).forEach((row, r) => {
    const widths = row.map(id => sizeOf(id).w)
    const rowW = widths.reduce((a, b) => a + b, 0) + (row.length - 1) * THREAD_GAP_X
    let x = p.x + USER_W / 2 - rowW / 2
    const y = p.y + INBOX_H + THREAD_DROP + r * (DOG_H + THREAD_GAP_Y)
    row.forEach((id, i) => { out.set(id, { x, y }); x += widths[i]! + THREAD_GAP_X })
  })
  return out
}
/** The room the chips under the tile take (`placeTileChips`); 0 without any. */
export function tileChipsHeight(ids: readonly string[]): number {
  const rows = tileChipRows(ids).length
  return rows ? THREAD_DROP + rows * DOG_H + (rows - 1) * THREAD_GAP_Y : 0
}

/** World px kept clear between the org mailbox and any other card: room for a
 *  card's popped-out name above it and its hover hire tokens beside it. */
export const INBOX_CLEAR = 48

/** Where the ORG MAILBOX panel goes, given every other laid-out position
 *  (top-left corners; sizes from `sizeOf`). Its usual place is up and to the
 *  right of the eye. In the circle view the rings grow AROUND the eye, so a
 *  ring can reach that place (user report 2026-10-01). The panel then slides
 *  out along the same line from the eye, just far enough that no card comes
 *  within INBOX_CLEAR of it, and slides back when the cards go (user ruling:
 *  conservative — it keeps its usual place while nothing is drawn there).
 *  Exact, not stepped: each card is a rectangle the panel's centre must stay
 *  out of, so each blocks one interval of the line, and the answer is the
 *  first point at or past the usual place that no interval covers. */
/** The grant a hire draft opens with: a top-level draft pre-fills the org's
 *  default grant (50 unless configured); a report starts at 0. DraftNode's
 *  initial value, and what the canvas sizes the draft's credit bar from until
 *  the draft reports a change. */
export function draftOpeningGrant(draft: Pick<DraftState, 'parent'>, defaultTop: number | null | undefined,
  map: Map<string, CanvasNode> = new Map()): number {
  return isTopLevel(draft, map) ? (defaultTop ?? 50) : 0
}

export interface Box { x: number; y: number; w: number; h: number }

/** The ALWAYS-DRAWN furniture a card carries outside its own square, in world
 *  px, from the same numbers that draw it (styles.css, cards.tsx, docs.tsx):
 *   - the credit bar: `.cbar` sits at left −22px, 14px wide, standing on the
 *     card's bottom edge and `max(6, (seat + grant) · pxc)` tall (CreditBar),
 *     so a big holding rises far ABOVE the card (review-sol, 2026-10-01);
 *     the eye's is `.cbar-inf-wrap`, a fixed 220px;
 *   - the document chips: `.doc-chips` at left 100% + 3px, top 26px, a column
 *     of at most four (`docs.slice(-4)`) 21px chips 3px apart.
 *  `credits` is seat + grant for a card that draws a bar (live, not a bearer),
 *  omitted otherwise; `docs` is its presented-document count. */
export function cardFurniture(id: string, p: Pt, pxc: number,
  kit: { credits?: number; docs?: number }): Box[] {
  const { w, h } = sizeOf(id)
  const out: Box[] = []
  const bar = id === USER ? 220 : kit.credits != null ? Math.max(6, kit.credits * pxc) : 0
  if (bar > 0) out.push({ x: p.x - 22, y: p.y + h - bar, w: 14, h: bar })
  const n = Math.min(4, kit.docs ?? 0)
  if (n > 0) out.push({ x: p.x + w + 3, y: p.y + 26, w: 21, h: n * 21 + (n - 1) * 3 })
  return out
}

export function placeOrgInbox(t: Map<string, Pt>,
  furniture: (id: string, p: Pt) => Box[] = () => [],
  /** world px the panel also keeps clear BELOW itself: its thread chips (`threadChipsHeight`); 0 without any */
  below = 0): Pt | null {
  const eye = t.get(USER)
  if (!eye) return null
  const usual = { x: eye.x + USER_W + 260, y: eye.y - INBOX_H - 96 }
  const iw = USER_W, ih = INBOX_H
  const ox = eye.x + USER_W / 2, oy = eye.y + USER_H / 2
  const dx = usual.x + iw / 2 - ox, dy = usual.y + ih / 2 - oy
  const spans: [number, number][] = []
  const block = (b: Box) => {
    // the panel's centre must stay out of this box, grown by half the panel and the margin
    // (and, above the box, by what hangs under the panel)
    const x0 = b.x - iw / 2 - INBOX_CLEAR, x1 = b.x + b.w + iw / 2 + INBOX_CLEAR
    const y0 = b.y - ih / 2 - INBOX_CLEAR - below, y1 = b.y + b.h + ih / 2 + INBOX_CLEAR
    let lo = -Infinity, hi = Infinity
    for (const [o, d, a, c] of [[ox, dx, x0, x1], [oy, dy, y0, y1]] as const) {
      if (Math.abs(d) < 1e-12) { if (o <= a || o >= c) { lo = Infinity; break } continue }
      const s0 = (a - o) / d, s1 = (c - o) / d
      lo = Math.max(lo, Math.min(s0, s1)); hi = Math.min(hi, Math.max(s0, s1))
    }
    if (lo < hi && hi > 1) spans.push([lo, hi])
  }
  for (const [id, p] of t) {
    if (id === INBOX) continue
    block({ x: p.x, y: p.y, ...sizeOf(id) })
    for (const b of furniture(id, p)) block(b)
  }
  spans.sort((a, b) => a[0] - b[0])
  let s = 1
  for (const [lo, hi] of spans) {
    if (lo >= s) break
    if (hi > s) s = hi
  }
  return s === 1 ? usual : { x: ox + s * dx - iw / 2, y: oy + s * dy - ih / 2 }
}

// ------------------------------------------------------------- freeze kinds
// WHICH KIND OF FREEZE IS THIS? One classification, rendered three ways — the
// org banner's note (App.tsx), the desk badge (desk.tsx) and the compact card
// badge (cards.tsx). They are three registers of one question, and before this
// existed each made its own two-way test and every one of them ended in the
// same `else` reading "usage limit".
//
// ⚠ THAT DEFAULT IS THE BUG THIS FIXES, TWICE OVER. Every kind the payload
// could not describe fell through to "usage limit" and the display said it
// confidently:
//   · an AUTH freeze (`cause === "auth"`, the credential was rejected) carries
//     `limit: true` — it is a usage-limit freeze in SHAPE only. It read as
//     "usage limit hit", telling the operator to wait for capacity when the
//     fix is to replace a credential. ▶ really does resume it, so it is
//     counted; only the words were wrong.
// It was invisible until `ledger.tree()`'s frozen projection was taught to
// carry `cause`; it rebuilds the record key by key and silently drops
// whatever it does not name.
//
// ⚠ ORDER IS MEANING, not style. `limit_locked` outranks everything: a fable
// lock's clock can never fire, so naming any other kind there would promise a
// reset that nobody performs. `auth` outranks `limit` because it has the
// same shape but a different remedy. `balance` (an OpenRouter 402, 2026-09-05) likewise: limit-shaped, but
// the remedy is the key's credit or its in-flight requests, and after its
// bounded probes it parks until a person resumes it. `rate` (a Codex
// request-rate 429, `cause === "rate_limit"`, 2026-10-28) is a pure retry freeze
// like `connection` but is not a network drop: it read "usage limit" for an hour
// while the weekly window was at 10 %, and now says it retries in minutes.
// `connection` is last of the real kinds because it is the only one that
// retries itself without a stated cause.
export type FreezeKind = 'halted' | 'auth' | 'balance' | 'rate' | 'connection' | 'limit'

export function freezeKind(
  fz: { connection?: boolean | null; limit?: boolean | null
        cause?: string | null } | null | undefined,
  limitLocked?: boolean,
): FreezeKind | null {
  if (limitLocked) return 'halted'
  if (!fz) return null
  if (fz.cause === 'auth') return 'auth'
  if (fz.cause === 'balance') return 'balance'
  // a request-rate 429 retried in minutes: a pure retry, never a capacity wait
  if (fz.cause === 'rate_limit' && !fz.limit) return 'rate'
  // a PURE connection freeze only — a record carrying both flags is a limit
  // whose wake waits on the auto-resume toggle (D-122)
  if (fz.connection && !fz.limit) return 'connection'
  return 'limit'
}

// The two badge registers. They live here, beside the classification and as
// data, for one reason: as inline ternaries in the JSX they could not be
// tested for the property that actually matters — that every kind gets its
// OWN words. A collapsed branch (two kinds sharing a string) is exactly the
// failure being fixed, and it is invisible unless something compares the
// labels to each other. `freezelabel.test.ts` asserts both maps are TOTAL over
// FreezeKind and that no two kinds share a label.
// FR-27 · the primed-restart/relaunch chip's WORDS.
//
// Here rather than inline in App.tsx's header, for the reason the two freeze
// registers below are here: as a JSX ternary the one property that matters
// could not be tested. Standard callers need a prime which will restart the
// orgs reading this to say so, while the desktop-managed V2 caller needs to
// describe its installed-app relaunch without promising deployment.
//
// ⚠ The record is MACHINE-WIDE: api.py injects the same value into every org's
// tree, so most of this chip's audience did not arm it and is only finding out
// here. That is what the title has to serve — who armed it, why, whether THIS
// org gets cut, and how to stop it.
export interface PrimedChip { label: string; title: string; cutsUs: boolean }

/**
 * Build the prime status chip. `desktopManaged` selects the V2 relaunch words;
 * the default preserves the standard backend deployment wording.
 */
export function primedRestartChip(
  pr: { target?: string | null; by_org?: string | null
        by_node?: string | null; at?: string | null
        reason?: string | null; state?: string | null
        triggered_at?: string | null } | null | undefined,
  desktopManaged = false,
): PrimedChip | null {
  if (!pr) return null
  // The desktop V2 adapter keeps old target fields for persisted-record
  // compatibility, but every such record is consumed as an installed-app
  // relaunch. Standard callers retain the target-aware deployment wording.
  const cutsUs = desktopManaged || pr.target !== 'mailhub'
  if (pr.state === 'executing') {
    return {
      label: desktopManaged ? 'relaunch in progress...' : 'restart in progress...',
      title: [
        desktopManaged
          ? `triggered at ${fmtFull(pr.triggered_at) || '?'}; desktop relaunch has started`
          : `triggered at ${fmtFull(pr.triggered_at) || '?'}; deploy has started`,
        desktopManaged
          ? 'the installed Orgtree desktop and managed engine are relaunching'
          : cutsUs
            ? 'this backend is shutting down; every org on this machine will restart'
            : 'the mail hub container is rebuilding; agents here are NOT restarted',
        `originally armed by ${pr.by_org ?? '?'}/${pr.by_node ?? '?'}`
          + (pr.reason ? ` — ${pr.reason}` : ''),
      ].join('\n'),
      cutsUs,
    }
  }
  return {
    label: desktopManaged
      ? 'relaunch primed'
      : cutsUs
        ? (pr.target === 'both' ? 'restart primed (+ mail hub)' : 'restart primed')
        : 'mail hub restart primed',
    title: [
      `armed by ${pr.by_org ?? '?'}/${pr.by_node ?? '?'} at ${fmtFull(pr.at) || '?'}`
        + (pr.reason ? ` — ${pr.reason}` : ''),
      desktopManaged
        ? 'the installed Orgtree desktop and managed engine relaunch after the engine is idle and the operating system has been idle for at least 60 seconds'
        : cutsUs
          ? 'every org on this machine restarts, including this one'
          : 'rebuilds the mail hub container only — agents here are NOT restarted',
      desktopManaged
        ? 'nothing happens while the engine is busy; it fires by itself after the OS is idle'
        : 'nothing happens while anyone is mid-turn; it fires by itself once the machine is quiet',
      desktopManaged
        ? 'disarm with orgtree_prime_relaunch action=cancel'
        : 'disarm with orgtree_prime_restart action=cancel',
    ].join('\n'),
    cutsUs,
  }
}

/** The retry time of a rate-limit freeze, ready for a badge: `retrying 6:12 PM`
 *  in the viewer's zone. `until` is an ISO instant on an engine record, so it is
 *  never shown as is; `until_ts` (epoch seconds) wins when the record has it. */
export function rateRetryText(fz: { until?: string | null; until_ts?: number | null }): string {
  const when = fmtWhen(fz.until_ts ?? fz.until)
  return when ? `retrying ${when}` : 'retrying'
}

export const FREEZE_LABEL: Record<FreezeKind, string> = {
  halted: 'HALTED — fable lock',
  auth: 'credential rejected',
  balance: 'balance refused',
  rate: 'rate-limited',
  connection: 'network',
  limit: 'usage limit',
}

/** the 124px card's register — same kinds, shorter words */
export const FREEZE_LABEL_SHORT: Record<FreezeKind, string> = {
  halted: 'halted',
  auth: 'credential',
  balance: 'balance',
  rate: 'rate',
  connection: 'net',
  limit: 'limit',
}

// ------------------------------------------------ edge jump card placement
// user bug 2026-08-26: the jump cards sat at a fixed 6px from the window edge
// and overlapped the focused desk on a narrow window. Cards are SQUARE, and a
// focus glide fits one to min(vw, vh) − 48 centred, so on any window taller
// than it is wide the strip beside the desk is exactly 24px — while a full
// card wants 186. Worse, coworkers share a layout row, so the card's elevation
// lands mid-screen: over the chat text, not over a corner.
//
// Placement is chosen from the desk's MEASURED screen rect rather than from
// the window, so hand-zooming past the standard fit behaves the same way —
// including the case where the focus zoom is floored at Z_DESK and the desk
// overflows the viewport entirely (see centerOn), where the gutter goes
// negative and only the bare tab can sit in the desk's own padding.
//
// The shortage flips axes: a narrow window has thin gutters but a deep band
// above and below the desk, a wide window the reverse. So prefer the gutter,
// fall back to the band (which keeps the NAME — the thing worth keeping), and
// only shed content when neither has room. A near-square window is the one
// shape that is tight both ways, and that is what the tab form is for.
// ⚠ EJ_MID IS A MEASUREMENT, NOT A GUESS, and it must stay one. jsdom has no
// box model, so the unit test cannot check any of these against a rendered
// card — it can only assume them. `tests/edgejump_probe.py` renders the real
// markup against the real sheet in Edge and fails if a form outgrows its
// number here; it reads these constants directly out of this file so the two
// cannot drift apart. First measurement came in at 101.63px against a guessed
// 58 — the guess would have shipped cards that still covered the desk on any
// gutter between 66 and 110px, with the unit test green throughout.
export const EJ_EDGE = 6     // the card's inset from its edge of the free region
export const EJ_FULL = 180   // .edge-jump max-width — the named card
export const EJ_MID = 80     // measured 78.50 worst case (busy + unread dot)
export const EJ_H = 26       // card height
export const EJ_GAP = 8      // clearance insisted on between card and desk

export type EJForm = 'full' | 'mid' | 'tab'
export type EJRect = { x0: number; y0: number; x1: number; y1: number }

/** Placement is measured against `region` — the pin-free rectangle the camera
 *  aims at — not the window (user bug 2026-09-05: cards are z-index 7, pins
 *  10–16, so a card at the window edge under a docked pin is invisible).
 *
 *  ⚠ `region` is REQUIRED: defaulting it to the viewport would give a caller
 *  that forgot it the old placement back, silently. Passing the viewport IS
 *  the unpinned case and reduces every line here to the old arithmetic —
 *  edgejump.test.ts §7 holds that identity down.
 *
 *  Coordinates: `desk`, `elev` and `region` are all viewport-local, and the
 *  returned `inset` is the distance from the window edge on the card's own
 *  side — the space CSS `left`/`right` anchor in. Unpinned it is `EJ_EDGE`.
 */
export function edgeJumpPlacement(
  side: 'l' | 'r',
  desk: EJRect,
  vp: { width: number; height: number },
  elev: number,
  region: { x: number; y: number; w: number; h: number },
  obstacles: readonly EJRect[] = [],
): { form: EJForm; y: number; band: boolean; inset: number } {
  const put = edgeJumpBasePlacement(side, desk, vp, elev, region)
  if (!obstacles.length) return put
  // Reserve the expanded width too: hover/focus restores the name even on a tab.
  const width = EJ_FULL
  const x = side === 'l' ? put.inset : vp.width - put.inset - width
  const intersects = (a: EJRect, b: EJRect) =>
    a.x0 < b.x1 + EJ_GAP && a.x1 > b.x0 - EJ_GAP
    && a.y0 < b.y1 + EJ_GAP && a.y1 > b.y0 - EJ_GAP
  const rect = (x0: number, y: number): EJRect =>
    ({ x0, x1: x0 + width, y0: y - EJ_H / 2, y1: y + EJ_H / 2 })
  if (!obstacles.some(o => intersects(rect(x, put.y), o))) return put
  // Try vertical clearance first. In a very short viewport the controls may
  // occupy the whole edge, so also allow an inset past their horizontal edge.
  const xs = [x, EJ_EDGE, vp.width - EJ_EDGE - width,
    ...obstacles.flatMap(o => [o.x1 + EJ_GAP, o.x0 - EJ_GAP - width])]
  const ys = [put.y, region.y + EJ_H / 2, region.y + region.h - EJ_H / 2,
    desk.y0 - EJ_GAP - EJ_H / 2, desk.y1 + EJ_GAP + EJ_H / 2,
    ...obstacles.flatMap(o => [o.y0 - EJ_GAP - EJ_H / 2, o.y1 + EJ_GAP + EJ_H / 2])]
  let best: { x: number; y: number; score: number } | undefined
  // A pin-free sliver may not hold an expanded card. As with a fully blocked
  // region, degrade to the viewport rather than covering the navigation HUD.
  for (const bounds of [region, { x: 0, y: 0, w: vp.width, h: vp.height }]) {
    for (const cx of xs) for (const cy of [...ys, EJ_H / 2, vp.height - EJ_H / 2]) {
      const box = rect(cx, cy)
      if (box.x0 < bounds.x || box.x1 > bounds.x + bounds.w
        || box.y0 < bounds.y || box.y1 > bounds.y + bounds.h
        || obstacles.some(o => intersects(box, o))) continue
      const actualWidth = put.form === 'full' ? EJ_FULL : put.form === 'mid' ? EJ_MID : 22
      const actual = side === 'l' ? { ...box, x1: box.x0 + actualWidth }
        : { ...box, x0: box.x1 - actualWidth }
      const score = (intersects(actual, desk) ? 1e9 : 0)
        + Math.abs(cx - x) * 1e4 + Math.abs(cy - put.y)
      if (!best || score < best.score) best = { x: cx, y: cy, score }
    }
    if (best) break
  }
  return best ? { ...put, y: best.y,
    inset: side === 'l' ? best.x : vp.width - best.x - width } : put
}

function edgeJumpBasePlacement(
  side: 'l' | 'r', desk: EJRect, vp: { width: number; height: number }, elev: number,
  region: { x: number; y: number; w: number; h: number },
): { form: EJForm; y: number; band: boolean; inset: number } {
  const rx0 = region.x, rx1 = region.x + region.w
  const ry0 = region.y, ry1 = region.y + region.h
  const inset = (side === 'l' ? rx0 : vp.width - rx1) + EJ_EDGE
  const gutter = side === 'l'
    ? desk.x0 - (rx0 + EJ_EDGE)
    : (rx1 - EJ_EDGE) - desk.x1
  // the neighbour's own elevation, kept inside the region
  const atElev = Math.min(ry1 - EJ_H, Math.max(ry0 + EJ_H, elev))
  if (gutter >= EJ_FULL + EJ_GAP) return { form: 'full', y: atElev, band: false, inset }
  // the free band above / below the desk, whichever is deeper. No clamp here:
  // the band is inside the region by construction, and clamping would push a
  // card in a shallow band back down onto the desk.
  const above = desk.y0 - ry0, below = ry1 - desk.y1
  if (Math.max(above, below) >= EJ_H + EJ_GAP) {
    return {
      form: 'full', band: true, inset,
      y: above >= below ? ry0 + above / 2 : ry1 - below / 2,
    }
  }
  if (gutter >= EJ_MID + EJ_GAP) return { form: 'mid', y: atElev, band: false, inset }
  return { form: 'tab', y: atElev, band: false, inset }
}

export const ease = (t: number) => (t < 0.5 ? 4 * t * t * t : 1 - Math.pow(-2 * t + 2, 3) / 2)

/** The VISIBLE form of a state word — the agent's reported status
 *  (working|done|blocked|idle), the observed turn state (active|queued|
 *  compacting) or a node state (archived…) — in Title Case, the same on the
 *  zoom card, the tray and the desk (user 2026-09-07: "match Working/Active/
 *  Idle/Blocked between zoom and desk"). Display only: the value itself, the
 *  class names built from it and sentence-case tooltips are untouched. An
 *  underscore reads as a space ("in_progress" → "In progress"). */
export const stateLabel = (word: string | null | undefined): string => {
  const w = String(word ?? '').replace(/_/g, ' ')
  return w ? w.charAt(0).toUpperCase() + w.slice(1) : w
}

/** WHEN THIS AGENT WAS LAST TOUCHED, as epoch ms — the END OF ITS LAST TURN.
 *
 *  This is the same clock FR-23's card badge already shows (`TurnStat.at`,
 *  written unconditionally at turn completion, killed turns included), chosen
 *  again here so a pile row and that agent's card can never disagree about how
 *  long ago it last did anything. The two alternatives were both worse:
 *    · `last_status.at` exists only when the agent CHOSE to report a status,
 *      so a busy agent that never called orgtree_status would read as older
 *      than one that reported once and then idled (FR-23 rejected it for the
 *      same reason).
 *    · `archived_at` is the retire time, and a dissolve stamps an entire
 *      subtree with ONE instant — the order it produces for the common case
 *      (a team retired together) is a single tie, i.e. no order at all.
 *
 *  0 = never ran. A positive timestamp always beats it, so a fresh hire that
 *  was retired without ever taking a turn sorts to the BOTTOM. It is 0 and not
 *  -Infinity deliberately: `-Infinity - -Infinity` is NaN, and a comparator
 *  that returns NaN silently leaves the array in an arbitrary order. */
export const lastTouched = (n: CanvasNode | undefined | null): number => {
  const at = n?.turns?.[n.turns.length - 1]?.at
  const t = at ? Date.parse(at) : NaN
  return Number.isFinite(t) ? t : 0
}

/** the order a pile's members are LISTED in, top row first (user request
 *  2026-08-27): most recently touched at the top, so the retirees you last
 *  worked with are the ones you do not have to scroll for.
 *
 *  Ties (and the never-ran block at the bottom) keep the order the picker used
 *  before this existed — newest-archived first, which is `list` reversed —
 *  because `Array.prototype.sort` is stable. So this only ever REFINES the old
 *  order; it never scrambles the members it has no clock for.
 *
 *  ⚠ It does NOT reorder `Pile.list` itself. `list` is the stack's own order
 *  and its last entry is the default front card; re-sorting it would silently
 *  move which retiree the canvas shows on top of the pile, which is a separate
 *  decision the user already controls by hand (and one persisted per-org in
 *  localStorage). This is a display order for the picker's rows, nothing more. */
export const pileOrder = (list: string[],
  map: Map<string, CanvasNode>): string[] =>
  [...list].reverse()
    .sort((a, b) => lastTouched(map.get(b)) - lastTouched(map.get(a)))

// ------------------------------------------------- the attention pip (D-169)
/** What the user's inbox pip shows, and whether it is the ATTENTION tier.
 *  `null` = show no pip at all. */
export interface AttentionPip {
  /** the number on the badge */
  count: number
  /** the ATTENTION tier: the pulsing accent badge (`.asks`) and the header
   *  bell's `.glow`. False = the quiet ordinary-unread badge. */
  urgent: boolean
  /** the control's tooltip. Here rather than at the call sites BECAUSE they
   *  had already drifted — see the ⚠ below. */
  title: string
}

/** THE user-inbox pip rule, in one place.
 *
 *  ⚠ WHY THIS IS A FUNCTION AND NOT FOUR TERNARIES. It used to be four:
 *  the header ask-bell (App.tsx), UserNode's pip and EyeDesk's pip
 *  (cards.tsx), and the compact map eye (OrgCanvas.tsx) each wrote
 *  `asks > 0 ? asks : unread` out by hand with its own title string — and
 *  they had ALREADY diverged before this feature (the bell's tooltip named
 *  the unread count alongside the asks; EyeDesk's said only "your inbox").
 *  Threading a THIRD input through four hand-written copies is exactly how
 *  one of them ends up wrong, and this codebase has paid for that shape more
 *  than once (freeze labels, three surfaces, one wrong default in each).
 *
 *  THE RULE. Attention = open asks + unread URGENT mail (D-169: an agent may
 *  tag user-bound mail urgent, and the inbox then pulses the way it does for
 *  an unanswered question). When that total is non-zero it OVERRIDES the
 *  ordinary unread count and pulses.
 *
 *  THE ZERO EDGE, stated because the spec did not settle it: with nothing
 *  urgent and no ask open, an inbox holding ordinary unread mail falls back
 *  to the plain unread count, NOT pulsing — 12 unread reads "12", quietly.
 *  The two branches are named (`attention` vs `unread`) rather than nested
 *  so which is which can be read rather than inferred.
 *
 *  ⚠ `urgent_unread` is a SUBSET of `user_inbox_count` (both count entries
 *  still sitting in `user_inbox`, which is what unread means server-side),
 *  so the title lists them side by side and never adds them together. */
export const attentionPip = (t: {
  asks_open?: number | null
  urgent_unread?: number | null
  user_inbox_count?: number | null
}): AttentionPip | null => {
  const asks = t.asks_open ?? 0
  const urgent = t.urgent_unread ?? 0
  const unread = t.user_inbox_count ?? 0
  const attention = asks + urgent
  if (attention > 0) {
    const parts: string[] = []
    if (asks > 0) parts.push(`${asks} ask${asks > 1 ? 's' : ''} waiting on your answer`)
    if (urgent > 0) parts.push(`${urgent} urgent mail`)
    if (unread > 0) parts.push(`${unread} unread`)
    return { count: attention, urgent: true, title: parts.join(' · ') }
  }
  return unread > 0
    ? { count: unread, urgent: false, title: `${unread} unread` }
    : null
}

/** the gallery button's corner count (user request 2026-09-03): documents
 *  presented by agents that are CURRENTLY HIRED — the same set the gallery
 *  lists with "show retired agents" unticked, and the same badge idiom as
 *  the unread-mail count beside it.
 *
 *  Counted off the TREE, not a second poll: the tree payload already carries
 *  each node's own `documents` metadata, and a LIVE node is never one of the
 *  ones `org_children` hides — that hiding only ever affects an archived
 *  node with a successor, which by definition is not currently hired. So the
 *  walk is authoritative for exactly this question, and the button costs
 *  nothing that was not already being fetched.
 *
 *  WHAT IT DOES NOT COUNT, both deliberate:
 *  · dismissed cards — the server drops those from `documents` outright, so
 *    they are gone here for free. The user removed them; counting them would
 *    make the badge un-clearable.
 *  · EVICTED cards — the gallery still LISTS those (a tombstone: the title
 *    survives, the body does not), so the badge can read one lower than the
 *    rows on screen. That is the intended reading: this badge counts
 *    documents there is something to go and read, the way the mail count
 *    counts mail you can open. A tombstone is a record, not an errand. */
export interface DocCountNode {
  state?: string | null
  documents_count?: number
  documents?: { id: string }[] | null
  children?: DocCountNode[] | null
}

export const activeDocCount = (roots: DocCountNode[] | null | undefined): number => {
  let n = 0
  const walk = (list: DocCountNode[] | null | undefined): void => {
    for (const node of list ?? []) {
      if (node.state === 'live') n += node.documents_count ?? (node.documents ?? []).length
      walk(node.children)
    }
  }
  walk(roots)
  return n
}

// chat markdown: gfm + hard line breaks, sanitized (agents echo web content).
// №21: cached by text identity — every streamed token used to re-parse the
// ENTIRE visible transcript (~8 Hz × every message × every open panel)
const _mdCache = new Map<string, { __html: string }>()
/** THE LIVE TEXT'S OWN CACHE, and the reason it is separate from `_mdCache`.
 *
 *  A streaming draft is a NEW STRING on every flush, so it is a new key every
 *  time: a miss, a parse, an insert AND an eviction. Sharing the 800-entry LRU
 *  with settled transcript rows meant a stream of a few hundred tokens evicted
 *  every row on screen, and the next render re-parsed the whole transcript
 *  from source — the stream paying for itself twice over and the transcript
 *  paying for the stream.
 *
 *  Four entries is enough for what live text needs a cache FOR: one desk's
 *  draft and thought, re-rendered several times for the same text by a
 *  composer keystroke or a sibling's update. It is not trying to remember a
 *  draft from a minute ago — that text is gone, replaced by the durable row,
 *  and a hit on it would never come. */
const _mdLive = new Map<string, { __html: string }>()
const MD_LIVE_MAX = 4
// №16: outside code fences and inline code, a bare <Token> parses as an HTML
// tag — DOMPurify then strips it and keeps only the inner text, so
// `Sync<float3>` silently became `Sync` and changed the sentence's meaning.
// Escape `<` in plain prose; fenced/inline code is already safe.
// Review C8: the old closed-fence regex OVER-escaped inside every block it
// didn't recognise — an UNTERMINATED fence (every streaming code block, on
// every delta until the closing ``` arrives), ~~~ fences, and 4-space
// indented blocks all rendered a literal "&lt;". Line-walk instead: one
// inCode flag, an unterminated opener stays open to EOF, and only prose
// lines are escaped (inline `spans` protected within them).
/** ⚠ THE ONE `<` THAT IS NOT PROSE: the one that OPENS a CommonMark
 *  angle-bracket link destination, `](<…>)`. №16's escaping does not know the
 *  difference, and that is the whole of the Windows-file-link bug — a target
 *  like `](<C:\Users\…\Orgtree Setup 2.1.2-3.exe>)` had its `<` turned into
 *  `&lt;`, the destination stopped being a destination, and the reader was
 *  shown the raw markdown instead of a link.
 *
 *  ⚠ THE ANGLE FORM IS NOT OPTIONAL FOR THESE PATHS, which is why this cannot
 *  be answered by telling agents to write them differently. An UNBRACKETED
 *  destination may not contain spaces, and real Windows paths do — "Orgtree
 *  v2", "Orgtree Setup 2.1.2-3.exe". Both reproduced forms are spaced, so
 *  without the brackets there is no syntax that parses at all.
 *
 *  ⚠ WHAT MAY FOLLOW THE `>` IS SPELLED OUT, AND THAT IS THE SAFETY PROPERTY.
 *  Only what CommonMark actually allows there — optional spaces, an optional
 *  quoted or parenthesised title, then `)`. The loose version of this rule is
 *  a live hole, and it is not hypothetical: the first draft matched
 *  `>` `[^)\n]*` `)`, which happily swallowed `](<script>alert(1)` out of
 *  ordinary prose, spared that `<`, and let the sanitizer delete the tag and
 *  the text with it. §6 of `windowslinks.test.ts` caught it. Anything that is
 *  not a genuine destination keeps the old escaping, so the worst case here is
 *  the behaviour that already shipped, never a weaker one. */
const LINK_DEST =
  /(\]\(<[^<>\n]*>(?:[ \t]+(?:"[^"\n]*"|'[^'\n]*'|\([^()\n]*\)))?[ \t]*\))/

/** An absolute Windows target as a destination the REST OF THE PIPELINE can
 *  already carry: `C:\dir\f.exe`, `C:/dir/f.exe` and `/C:/dir/f.exe` all
 *  become `/C:/dir/f.exe`. `null` for anything that is not one.
 *
 *  ⚠ WHY THE LEADING SLASH IS THE WHOLE TRICK, and why there is no DOMPurify
 *  configuration anywhere in this change. `href="C:\…"` is destroyed by the
 *  sanitizer: `C:` reads as an unknown URI SCHEME, so the anchor survives and
 *  its href does not. A leading `/` makes the same target an ordinary
 *  path-absolute URL, which the default rules already accept — so the exact
 *  path reaches the far side WITHOUT the sanitizer being loosened by one
 *  character. That is how acceptance condition 3 is met: nothing is permitted
 *  that was not permitted before, and no new scheme can enter here.
 *
 *  ⚠ THE DRIVE LETTER'S CASE IS PRESERVED, not upper-cased. Windows does not
 *  care, but the user's own text is not ours to rewrite, and `data-local-path`
 *  is supposed to be what they wrote.
 *
 *  ⚠ NOT A CONTAINMENT CHECK, and deliberately so (user ruling, 2026-09-13):
 *  ANY absolute path may become a link. That is safe only because a click
 *  REVEALS the file in Explorer and can never launch it — the two halves are
 *  one decision. Widening the click must revisit this. */
export function winFileHref(dest: string): string | null {
  const m = /^\/?([A-Za-z]):[\\/](.*)$/.exec(dest)
  return m ? `/${m[1]!}:/${m[2]!.replace(/\\/g, '/')}` : null
}

/** The inverse, for the rendered anchor: `/C:/dir/f.exe` → `C:\dir\f.exe`,
 *  the native path `shell.showItemInFolder` is given. */
export function winFilePath(href: string): string | null {
  const m = /^\/([A-Za-z]):\/(.*)$/.exec(href)
  return m ? `${m[1]!}:\\${m[2]!.replace(/\//g, '\\')}` : null
}

/** Absolute POSIX (Linux, macOS) local files are links too, but ONLY off Windows:
 *  there a leading-slash path is a plausible file, while on Windows it never
 *  was one and stays exactly as written (USER 2026-11-16 md4343645e6d2,
 *  @item:orgtree/linux-clicking-a-file-link-opens-the-browser-at-h). A
 *  path-absolute href that stays un-normalized resolves against the app's own
 *  origin, so on Linux a click used to open the browser at the engine's address.
 *  A click still only REVEALS the file (same ruling as the Windows links). */
let platformOverride: string | null = null
/** tests only: pretend to be another desktop ('Win32', 'Linux x86_64', 'MacIntel'), null to restore */
export const setLinkPlatformForTests = (p: string | null) => { platformOverride = p }
const onWindows = (): boolean =>
  /Win/i.test(platformOverride ?? (typeof navigator !== 'undefined' ? (navigator.platform || navigator.userAgent || '') : ''))

/** `dest` (already percent-decoded) as a native POSIX path, or null: it must be
 *  absolute, not `//host…`, not one of the app's own routes (`/`, `/index.html`,
 *  `/o/<org>`) and not the engine's `/api/` space. */
export function posixFilePath(dest: string): string | null {
  if (onWindows() || !/^\/[^/\0]/.test(dest) || /^\/api\//.test(dest) || isAppPath(dest)) return null
  return dest
}

/** `](<C:\a b\c.exe>)` → `](</C:/a b/c.exe>)`, leaving a non-Windows
 *  destination (a URL, a POSIX path, a relative file) exactly as written. */
const normalizeAngleDest = (seg: string) =>
  seg.replace(/^\]\(<([^<>\n]*)>/, (all, dest: string) => {
    const href = winFileHref(dest)
    return href === null ? all : `](<${href}>`
  })

/** The same for a BARE destination, `](C:\dir\f.exe)`. CommonMark forbids
 *  spaces there, so this form only ever reaches paths that have none — which
 *  is exactly why the angle form above cannot be dropped. Matching is narrow
 *  on purpose: a drive letter, a separator, then no whitespace, parens or
 *  angle brackets until the close. */
const BARE_WIN_DEST = /\]\(([A-Za-z]:[\\/][^()<>\s]*)\)/g

/** A local drive file URL is a valid Markdown target, but DOMPurify quite
 *  correctly removes `file:` from hrefs. Convert only the empty-authority
 *  form (a drive letter, or on Linux/macOS an absolute path) into the existing reveal-only path before
 *  sanitizing. Remote `file://host/...` and other file URLs stay unsupported. */
const LOCAL_FILE_URI_DEST = /(^|[^!])\[([^\]\n]*)\]\((file:\/\/\/[^()\s<>]*)\)/gi
const normalizeLocalFileUri = (all: string, before: string, label: string,
                               dest: string) => {
  try {
    const url = new URL(dest)
    if (url.protocol !== 'file:' || url.hostname || url.username || url.password
      || url.port || url.search || url.hash) return all
    const path = decodeURIComponent(url.pathname)
    const href = winFileHref(path) ?? posixFilePath(path)
    return href === null ? all : `${before}[${label}](<${href}>)`
  } catch {
    return all
  }
}

const escapeProse = (s: string) => s
  .replace(LOCAL_FILE_URI_DEST, normalizeLocalFileUri)
  .replace(BARE_WIN_DEST, (all, dest: string) => {
    const href = winFileHref(dest)
    return href === null ? all : `](${href})`
  })
  .split(LINK_DEST)
  .map((seg, k) => (k % 2 ? normalizeAngleDest(seg) : seg.replace(/</g, '&lt;')))
  .join('')
/** Split a single line into alternating [prose, codeSpan, prose, codeSpan, ...]
 *  segments using CommonMark's exact backtick-run length matching rule, so
 *  multi-backtick spans like `` `` `@<name>` `` `` stay intact as one code span. */
export const splitInlineCodeSpans = (line: string): string[] => {
  const parts: string[] = []
  let proseStart = 0
  let i = 0
  while (i < line.length) {
    if (line[i] !== '`') {
      i++
      continue
    }
    let openEnd = i
    while (openEnd < line.length && line[openEnd] === '`') openEnd++
    const tickLen = openEnd - i
    let j = openEnd
    let closeEnd = -1
    while (j < line.length) {
      if (line[j] !== '`') {
        j++
        continue
      }
      let runEnd = j
      while (runEnd < line.length && line[runEnd] === '`') runEnd++
      if (runEnd - j === tickLen) {
        closeEnd = runEnd
        break
      }
      j = runEnd
    }
    if (closeEnd !== -1) {
      parts.push(line.slice(proseStart, i))
      parts.push(line.slice(i, closeEnd))
      proseStart = closeEnd
      i = closeEnd
    } else {
      i = openEnd
    }
  }
  parts.push(line.slice(proseStart))
  return parts
}

/** Return `src` with fenced code blocks, indented code blocks, and inline
 *  backtick code spans replaced by spaces so prose scanners (`@user`, etc.)
 *  never trigger on code. */
export const stripMarkdownCode = (src: string): string => {
  const lines = src.split('\n')
  let fence: { ch: string; len: number } | null = null
  let indented = false
  let prevBlank = true
  for (let i = 0; i < lines.length; i++) {
    const l = lines[i]!
    const openMatch = /^ {0,3}(`{3,}[^`\n]*|~{3,}.*)$/.exec(l)
    const closeMatch = /^ {0,3}(`{3,}|~{3,})[ \t]*$/.exec(l)
    if (fence) {
      if (closeMatch && closeMatch[1]![0] === fence.ch && closeMatch[1]!.length >= fence.len) fence = null
      prevBlank = false
      lines[i] = ''
      continue
    }
    if (openMatch) {
      const run = /^(`{3,}|~{3,})/.exec(openMatch[1]!)![1]!
      fence = { ch: run[0]!, len: run.length }
      prevBlank = false
      lines[i] = ''
      continue
    }
    const blank = /^\s*$/.test(l)
    if (indented) {
      if (!blank && !/^(?: {4}|\t)/.test(l)) indented = false
      else { prevBlank = blank; lines[i] = ''; continue }
    } else if (prevBlank && /^(?: {4}|\t)/.test(l) && !blank) {
      indented = true
      prevBlank = false
      lines[i] = ''
      continue
    }
    prevBlank = blank
    const parts = splitInlineCodeSpans(l)
    for (let j = 1; j < parts.length; j += 2) {
      parts[j] = ' '
    }
    lines[i] = parts.join('')
  }
  return lines.join('\n')
}

const escapeAngles = (src: string) => {
  const lines = src.split('\n')
  let fence: { ch: string; len: number } | null = null   // {ch, len} of the open fence
  let indented = false                   // inside a 4-space indented block
  let prevBlank = true                   // indented blocks open after a blank
  for (let i = 0; i < lines.length; i++) {
    const l = lines[i]!
    const openMatch = /^ {0,3}(`{3,}[^`\n]*|~{3,}.*)$/.exec(l)
    const closeMatch = /^ {0,3}(`{3,}|~{3,})[ \t]*$/.exec(l)
    if (fence) {
      // closed only by a run of the SAME char, at least as long as the opener
      if (closeMatch && closeMatch[1]![0] === fence.ch && closeMatch[1]!.length >= fence.len) fence = null // nUIA: group 1 is unconditional in the regex
      prevBlank = false
      continue
    }
    if (openMatch) {
      const run = /^(`{3,}|~{3,})/.exec(openMatch[1]!)![1]!
      fence = { ch: run[0]!, len: run.length } // nUIA: group 1 is unconditional and non-empty ({3,})
      prevBlank = false
      continue
    }
    const blank = /^\s*$/.test(l)
    if (indented) {
      if (!blank && !/^(?: {4}|\t)/.test(l)) indented = false
      else { prevBlank = blank; continue }
    } else if (prevBlank && /^(?: {4}|\t)/.test(l) && !blank) {
      indented = true
      prevBlank = false
      continue
    }
    prevBlank = blank
    // prose line: escape < outside inline `spans` (including multi-backtick spans)
    const parts = splitInlineCodeSpans(l)
    for (let j = 0; j < parts.length; j += 2) {
      parts[j] = escapeProse(parts[j]!)
    }
    lines[i] = parts.join('')
  }
  return lines.join('\n')
}
// click-to-copy on code blocks: every <pre> gets wrapped in a .codewrap with a
// copy button as a SIBLING (not a child of the scrolling <pre> — an absolute
// child would ride along on horizontal scroll, and its label would pollute
// pre.textContent). Injected AFTER DOMPurify, so the markup is ours; a spoofed
// button in agent output is harmless — the handler only ever reads code text.
export const CopyIcon =
  '<svg viewBox="0 0 16 16" width="12" height="12" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true">'
  + '<rect x="5.5" y="5.5" width="8" height="8" rx="1.5"/><path d="M10.5 3.5v-1a1 1 0 0 0-1-1h-6a1 1 0 0 0-1 1v6a1 1 0 0 0 1 1h1"/></svg>'
const CheckIcon =
  '<svg viewBox="0 0 16 16" width="12" height="12" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">'
  + '<path d="M3 8.5l3.5 3.5L13 4.5"/></svg>'
const wrapCodeBlocks = (html: string, imgBase?: string, agentHtmlResponse?: boolean) => {
  // ⚠ `<a` BELONGS IN THIS GUARD. Without it the local-file pass below is
  // simply never reached for the ordinary case — one link in a line of prose,
  // no code block and no image — and the feature silently does nothing on
  // exactly the message the user reported.
  if (!html.includes('<pre') && !html.includes('<img')
    && !html.includes('<a')) return html
  const tpl = document.createElement('template')
  tpl.innerHTML = html
  // DOMPurify removes unsupported schemes such as `file://host/...` but can
  // leave their now-inert <a> element behind. `.md a` is intentionally
  // colored, so unwrap anchors with no surviving href to present them as plain
  // text instead of a blue, non-clickable link.
  tpl.content.querySelectorAll('a:not([href])').forEach(a => {
    a.replaceWith(...Array.from(a.childNodes))
  })
  // render-inline-html-custom-responses: an explicit ```orgtree-html-response
  // fence becomes a sandboxed frame BEFORE the generic pre-wrapping below —
  // it has no code left to attach a copy button to once swapped.
  //
  // ⚠ SCOPE RULING: this is EXPLICITLY OPT IN PER CALL SITE, not "every
  // markdown surface" — `agentHtmlResponse` is true ONLY where `md()` is
  // rendering an agent's OWN chat response text (desk.tsx, gated on
  // `role === 'assistant'`). Mail bodies, the user's own messages, tool
  // output (`cmd_out`) and presented documents all call `md()` WITHOUT it,
  // and the exact same fence there renders as an inert, ordinary code block
  // — see the cache-key note on `md()` for why this can't leak between them.
  if (agentHtmlResponse) renderHtmlResponses(tpl.content, document)
  tpl.content.querySelectorAll('pre').forEach(pre => {
    const wrap = document.createElement('div')
    wrap.className = 'codewrap'
    pre.replaceWith(wrap)
    wrap.appendChild(pre)
    const btn = document.createElement('button')
    btn.type = 'button'
    btn.className = 'code-copy'
    btn.title = 'Copy code'
    btn.setAttribute('aria-label', 'Copy code')
    btn.innerHTML = CopyIcon
    wrap.appendChild(btn)
  })
  // Images are rewritten only after DOMPurify. Relative paths keep their
  // author-scoped /file resolution; absolute Windows paths and HTTP(S) URLs
  // use the guarded image endpoint. The endpoint validates bytes, size and
  // type, and never forwards app credentials to the remote host.
  tpl.content.querySelectorAll('img').forEach(img => {
    const raw = img.getAttribute('src') ?? ''
    let src = raw
    try { src = decodeURIComponent(raw) } catch { /* malformed % — keep raw */ }
    const localPath = winFilePath(src) ?? posixFilePath(src)
    let fallbackHref = raw
    let blockedSource = !raw
    if (localPath) {
      img.setAttribute('src', `/api/markdown-image?path=${encodeURIComponent(localPath)}`)
      fallbackHref = '#'
    } else if (/^(?:https?:)?\/\//i.test(src)) {
      // The endpoint rejects embedded credentials before making a request.
      try {
        const remote = new URL(src, document.baseURI)
        img.setAttribute('src', `/api/markdown-image?url=${encodeURIComponent(remote.href)}`)
        fallbackHref = remote.href
      } catch {
        // Still route the string through the validator; never let a malformed
        // HTTP(S) source escape as a direct browser request.
        img.setAttribute('src', `/api/markdown-image?url=${encodeURIComponent(src)}`)
      }
    } else if (imgBase && src && !/^([a-z][a-z0-9+.-]*:|\/|#)/i.test(src)) {
      // marked encodes spaces; decode then encode exactly once for /file.
      img.setAttribute('src', imgBase + encodeURIComponent(src))
      fallbackHref = img.getAttribute('src') ?? raw
    } else if (/^[a-z][a-z0-9+.-]*:/i.test(src)) {
      // Data/blob/file and other schemes can bypass the image-byte validator
      // (notably data:image/svg+xml), so leave only the fallback visible.
      img.removeAttribute('src')
      fallbackHref = '#'
      blockedSource = true
    }
    if (blockedSource) {
      img.removeAttribute('src')
      fallbackHref = '#'
    }
    img.setAttribute('loading', 'lazy')

    const fallback = document.createElement('a')
    fallback.className = 'md-image-fallback'
    fallback.textContent = img.getAttribute('alt') || src || 'Open image'
    fallback.setAttribute('href', fallbackHref)
    if (localPath) {
      fallback.classList.add('local-file')
      fallback.setAttribute('data-local-path', localPath)
      fallback.setAttribute('title', localFileTitle(localPath))
      fallback.setAttribute('title', `Show in folder — ${localPath}`)
    } else if (/^https?:\/\//i.test(fallbackHref)) {
      fallback.setAttribute('target', '_blank')
      fallback.setAttribute('rel', 'noopener noreferrer')
    }

    const parentLink = img.closest('a')
    if (parentLink) {
      // Avoid invalid nested anchors. If the image fails, the existing link
      // becomes the image fallback and retains the usual local-file behavior.
      img.dataset.imageFallbackHref = fallbackHref
      img.dataset.imageFallbackText = fallback.textContent
      if (localPath) img.dataset.imageFallbackLocalPath = localPath
      if (blockedSource) {
        parentLink.setAttribute('href', '#')
        parentLink.textContent = fallback.textContent
        parentLink.classList.add('md-image-fallback', 'failed')
      }
    } else {
      const wrap = document.createElement('span')
      wrap.className = 'md-image-embed'
      img.replaceWith(wrap)
      wrap.append(img, fallback)
      if (blockedSource) wrap.classList.add('failed')
    }
  })
  // local file links (user ruling 2026-09-13): a destination normalized to
  // `/C:/…` by `winFileHref` is an absolute WINDOWS FILE, not a route on this
  // app. Carry the native path on the element and make the anchor itself
  // inert; `revealFileFromEvent` does the rest on click.
  //
  // ⚠ THE href IS REPLACED, NOT KEPT, and that is a correctness fix rather
  // than tidiness. `/C:/…` is a path-absolute URL, so leaving it would make a
  // click navigate the SPA to `<origin>/C:/…` — the app would either 404 or
  // walk off its own route, which is a worse outcome than the literal text
  // this feature set out to fix.
  //
  // Runs on SANITIZED html and writes through setAttribute, so the path is
  // never re-parsed as markup — the same rule the image pass above follows.
  tpl.content.querySelectorAll('a[href]').forEach(a => {
    const raw = a.getAttribute('href') ?? ''
    let href = raw
    // marked percent-encodes the spaces these paths are full of; exactly one
    // layer comes back off, and a malformed % keeps the raw text rather than
    // throwing the whole render away.
    try { href = decodeURIComponent(raw) } catch { /* malformed % — keep raw */ }
    const native = winFilePath(href) ?? posixFilePath(href)
    if (native === null) return
    a.setAttribute('data-local-path', native)
    a.setAttribute('class', `${a.getAttribute('class') ?? ''} local-file`.trim())
    a.setAttribute('title', `Show in folder — ${native}`)
    a.setAttribute('href', '#')
  })
  return tpl.innerHTML
}
// one delegated listener for every panel (content is innerHTML, so per-element
// React handlers don't exist). Streaming re-renders replace the button node,
// which simply drops the transient ✓ state — harmless.
export function copyCodeFromEvent(e: { target: EventTarget | null }) {
  // no `instanceof HTMLButtonElement` here — that global doesn't exist in the
  // node+jsdom test scope and the check threw on every unrelated click
  const btn = (e.target as Element | null)?.closest?.('button.code-copy')
  if (!btn) return
  const pre = btn.closest('.codewrap')?.querySelector('pre')
  // innerText, not textContent — the diff pre renders each line as a <div>,
  // whose textContent concatenates with NO newlines
  const text = (pre?.innerText ?? '').replace(/\n$/, '')
  btn.ownerDocument.defaultView?.navigator.clipboard?.writeText(text).then(() => {
    btn.innerHTML = CheckIcon
    btn.classList.add('copied')
    setTimeout(() => {
      if (!btn.isConnected) return
      btn.innerHTML = CopyIcon
      btn.classList.remove('copied')
    }, 1200)
  }).catch(() => {})
}
/** Clicking a local file link REVEALS it in the OS file manager — Explorer
 *  opens with the file selected and nothing is ever launched.
 *
 *  ⚠ REVEAL, NEVER OPEN, AND THAT IS THE POINT (user ruling, 2026-09-13). The
 *  reported target was an installer. Opening a file the way a double-click
 *  does would turn every link an agent writes into chat into a one-click way
 *  to RUN a program — including text an agent merely copied from a web page.
 *  Revealing cannot: the user sees the file in its folder and decides. Any
 *  later change here that reaches for a launcher instead of a reveal is
 *  reversing a decision the user made on the safety argument, not refactoring.
 *
 *  Returns whether it handled the event, so callers can tell.
 *
 *  ⚠ IT CANCELS THE NAVIGATION BEFORE ASKING ANYTHING ELSE. The anchor is
 *  left as `href="#"` by the render pass, and letting that through would push
 *  a history entry and strand the reader at the top of the panel. */
export function revealFileFromEvent(e: {
  target: EventTarget | null
  preventDefault?: () => void
}): boolean {
  // no `instanceof HTMLAnchorElement` — that global is absent in the
  // node+jsdom test scope, the same reason copyCodeFromEvent avoids it
  const a = (e.target as Element | null)?.closest?.('a[data-local-path]')
  if (!a) return false
  e.preventDefault?.()
  // Tool rows retain unresolved identities for copying, but never treat a
  // failed/pending status (or a relative path without cwd) as an openable file.
  const state = a.getAttribute('data-local-file-state')
  if (a.getAttribute('data-local-relative') === 'true' || (state && state !== 'present')) return true
  const path = a.getAttribute('data-local-path')
  // a window of an organization on a remote engine: the file is on that engine's
  // computer, so this one is not asked to show it (remotehere.ts)
  if (remoteHere()) return true
  // no bridge (browser, or a portal that never received one) → nothing
  // happens, rather than a thrown error taking the click handler down
  if (path) void desktop()?.revealFile?.(path)?.catch?.(() => {})
  return true
}

/** Failed inline images keep a readable, clickable destination. This is
 *  delegated because Markdown is installed with innerHTML. */
export function markdownImageFailed(e: { target: EventTarget | null }): void {
  const img = (e.target as Element | null)?.closest?.('img')
  if (!img) return
  const localPath = img.getAttribute('data-image-fallback-local-path')
  const href = img.getAttribute('data-image-fallback-href')
  if (!href) {
    img.closest('.md-image-embed')?.classList.add('failed')
    return
  }
  const parent = img.closest('a[href]')
  if (parent) {
    parent.setAttribute('href', href)
    parent.textContent = img.getAttribute('data-image-fallback-text') || img.getAttribute('alt') || 'Open image'
    parent.classList.add('md-image-fallback', 'failed')
    if (localPath) {
      parent.setAttribute('href', '#')
      parent.setAttribute('data-local-path', localPath)
      parent.setAttribute('title', localFileTitle(localPath))
      parent.classList.add('local-file')
      parent.setAttribute('title', `Show in folder — ${localPath}`)
    } else if (/^https?:\/\//i.test(href)) {
      parent.setAttribute('target', '_blank')
      parent.setAttribute('rel', 'noopener noreferrer')
    }
    return
  }
  img.closest('.md-image-embed')?.classList.add('failed')
}
if (typeof document !== 'undefined') {
  // CAPTURE, not bubble (docket v3-copy-button-on-code-blocks-in-the-agent-chat):
  // every PinFrame panel — the Attention view's desk, mail, the docket,
  // presentations — stops click propagation at its panel (modalpin.tsx), so a
  // bubbling listener never heard a copy click inside one and the button did
  // nothing. Popped-out windows already listen in capture (popout.tsx).
  // Local file links had the same fault and take the same fix.
  document.addEventListener('click', copyCodeFromEvent, true)
  document.addEventListener('click', revealFileFromEvent, true)
  document.addEventListener('error', markdownImageFailed, true)
}
/** `imgBase` (optional): the node-scoped /file URL prefix relative image
 *  srcs resolve against — pass `fileBase(slug, nid)` where the author's
 *  files are known; the cache keys on it (NUL joins the fields — it never
 *  occurs in a URL prefix, so two pairs cannot alias), and the same text
 *  rendered for two nodes never crosses.
 *
 *  `agentHtmlResponse` (optional, default off — render-inline-html-custom-
 *  responses): the ONE call passed `true` where the caller can vouch this
 *  text is a genuine agent chat response, and nowhere else. It is IN THE
 *  CACHE KEY for exactly the reason `imgBase` is: without it, an assistant
 *  message and a mail body that happened to hold the identical text could
 *  share one cache entry — whichever rendered first would decide whether
 *  BOTH surfaces got the live sandboxed frame, silently making the mail
 *  surface (which must stay inert) match whatever the chat surface did.
 *
 *  ⚠ THE FLAG GOES FIRST IN THE KEY, not last (redteam-opus, ac588dd
 *  review): a NUL is assumed never to occur inside `imgBase` — true today
 *  (it's a server-minted slug/node id, `fileBase(slug, nid)`), which is
 *  why joining fields on NUL is safe at all. But with the flag placed
 *  AFTER a variable-length `imgBase`, a NUL smuggled into `imgBase` could
 *  shift the field boundary and alias an agent-mode key with an inert
 *  one holding a differently-split `imgBase`+text — e.g. imgBase="x" in
 *  agent mode vs imgBase="x\0client-supplied" in inert mode collapsing to
 *  the same string. Leading with the flag means the FIRST character alone
 *  decides the mode before any variable-length field is read, so no
 *  content anywhere else in the key can ever cross it — the property no
 *  longer depends on the NUL-free assumption at all. */
export const md = (text: string | null | undefined,
                   imgBase?: string, agentHtmlResponse?: boolean,
                   /** this text is LIVE — a streaming draft or thought, a
                    *  different string on every flush. The HTML produced is
                    *  identical either way; only which cache holds it changes.
                    *  See `_mdLive`: live text must not evict the transcript. */
                   live?: boolean): { __html: string } => {
  // assignment 19: server-written prose carries its timestamps as canonical
  // instants in `⟦t:…⟧` tokens, and this is where they become the user's
  // local time. Doing it here rather than at each call site means every
  // rendered surface — chat, mail bodies, documents, the gallery — gets it,
  // and a durable row relocalises on every read instead of freezing what the
  // server saw when it wrote the row.
  //
  // ⚠ IT RUNS BEFORE THE CACHE KEY, NOT INSIDE THE MISS, and that ordering IS
  // the correctness of the cache. Keyed on the RAW text, one source string
  // has one entry forever — so a row first drawn in Asia/Jerusalem kept
  // serving Jerusalem's HTML after the zone changed, and a `clock` token
  // rendered "4:11 AM" today went on saying it after local midnight, when it
  // should have gained a date. Keying on the LOCALISED text makes the entry
  // identify what was actually drawn: change the zone or cross midnight and
  // the string differs, so it is a different key and a genuine miss.
  // (`mdlocaltime.test.ts` fails on the old key and passes on this one.)
  //
  // Hit-path cost is one `includes('⟦t:')` — `localizeStamps` returns its
  // input unchanged when there is no token, which is almost every string.
  const local = localizeStamps(text ?? '')
  const key = (agentHtmlResponse ? '1' : '0') + '\u0000' + (imgBase ?? '') + '\u0000' + local
  // A live string may already be in the settled cache — the same text arrives
  // again as a durable row a moment later — so a hit is taken from EITHER
  // side. Only the INSERT is separated, which is the half that does the harm.
  const store = live ? _mdLive : _mdCache
  const max = live ? MD_LIVE_MAX : 800
  let hit = store.get(key) ?? (live ? _mdCache.get(key) : undefined)
  if (hit === undefined) {
    hit = { __html: wrapCodeBlocks(sanitizeMarkdown(
      mathMarkdown.parse(escapeAngles(local),
        { gfm: true, breaks: true, async: false })), imgBase, agentHtmlResponse) }
    // LRU eviction, not clear-all (perf-redesign 2026-09-12): a long
    // expanded chat plus mail previews cycles past the bound, and the old
    // wholesale clear re-parsed EVERYTHING visible on the next paint.
    // Map iterates in insertion order, so the first key is the oldest.
    if (store.size > max) {
      const oldest = store.keys().next()
      if (!oldest.done) store.delete(oldest.value)
    }
    store.set(key, hit)
  } else {
    store.delete(key)             // re-insert: a hit is recent again
    store.set(key, hit)
  }
  return hit
}
/** The content of `md()` output that is exactly ONE paragraph, without its
 *  `<p>` box, or null when the HTML holds anything else. Text drawn inline (an
 *  option label, a question beside its label chip) then sits in the line as
 *  plain text did, while block structure keeps its boxes. A second paragraph
 *  is not one paragraph: unwrapping only the outer tags would leave a stray
 *  `</p><p>` pair inside. */
export const singleParagraph = (html: string): string | null =>
  /^<p>((?:(?!<\/?p[\s>])[\s\S])*)<\/p>\s*$/.exec(html)?.[1] ?? null
/** `md()` for text drawn inline: the same parsing and sanitizing, with a
 *  single paragraph unwrapped (`singleParagraph`). */
export const inlineMd = (text: string | null | undefined, imgBase?: string): { __html: string } => {
  const html = md(text, imgBase).__html
  return { __html: singleParagraph(html) ?? html }
}
/** What the CLI REPORTED about the messages a turn delivered, for the $ badge
 *  tooltip — OpenRouter lane only, absent everywhere else.
 *
 *  ⚠ THE WORD "SERVED" IS NOT AVAILABLE TO THIS SURFACE, and that is the whole
 *  point of the function. On a gateway lane the reported model is routinely an
 *  ECHO of the id that was requested, so "served by x-ai/grok-4.6" would be a
 *  claim about which machine answered that nothing here can support. It says
 *  `reported`, it names every distinct value rather than picking one, and when
 *  the turn saw more than one it says so instead of hiding it behind the last
 *  one. `partial` marks a turn whose per-message records hit their cap: the
 *  values listed are then the ones kept, so `mixed` is a floor and never a
 *  denial that the rest differed. */
export const reportedLabel = (r: {
  models?: string[]
  providers?: string[]
  mixed?: boolean
  truncated?: boolean
} | null | undefined): string => {
  const providers = (r?.providers ?? []).filter(Boolean)
  const models = (r?.models ?? []).filter(Boolean)
  if (!providers.length && !models.length) return ''
  const parts = [
    providers.length ? `upstream ${providers.join(', ')}` : '',
    models.length ? `model ${models.join(', ')}` : '',
  ].filter(Boolean)
  return `reported ${parts.join(' · ')}`
    + (r?.mixed ? ' (mixed)' : '')
    + (r?.truncated ? ' (partial)' : '')
}

export const smooth = (t: number) => t * t * (3 - 2 * t)

// ---- connection segments (world space). kind 'c' = cubic bezier, 'l' = line.
export type Seg =
  | { kind: 'l'; pts: [Pt, Pt] }
  | { kind: 'c'; pts: [Pt, Pt, Pt, Pt] }
export const segD = (s: Seg) => (s.kind === 'l'
  ? `M ${s.pts[0].x} ${s.pts[0].y} L ${s.pts[1].x} ${s.pts[1].y}`
  : `M ${s.pts[0].x} ${s.pts[0].y} C ${s.pts[1].x} ${s.pts[1].y}, `
    + `${s.pts[2].x} ${s.pts[2].y}, ${s.pts[3].x} ${s.pts[3].y}`)
export const segPoint = (s: Seg, t: number): Pt => {
  if (s.kind === 'l') {
    const [p, q] = s.pts
    return { x: p.x + (q.x - p.x) * t, y: p.y + (q.y - p.y) * t }
  }
  const [p0, p1, p2, p3] = s.pts, u = 1 - t
  return {
    x: u * u * u * p0.x + 3 * u * u * t * p1.x + 3 * u * t * t * p2.x + t * t * t * p3.x,
    y: u * u * u * p0.y + 3 * u * u * t * p1.y + 3 * u * t * t * p2.y + t * t * t * p3.y,
  }
}

// Escape closes any overlay panel (they had no keyboard exit at all)
const escapeStacks = new WeakMap<Document, { current: () => void }[]>()
/** `within` NAMES THE DOCUMENT instead of inferring it from the surface this
 *  hook is called in. Callers that live where they are drawn leave it out and
 *  keep `useSurfaceDocument()`. The context menu cannot: it is portaled into
 *  the document the press came from, which is not always the document its
 *  React position belongs to, and a stack in the wrong document is a stack the
 *  surface under the menu never shares — Escape would then close that surface
 *  through the open menu rather than closing the menu (see contextmenu.tsx). */
/** `rank`: a change re-registers the handler on top of the stack (a window brought to the front takes Escape first) */
export function useEsc(close: () => void, enabled = true, within?: Document | null, rank = 0) {
  const surfaceDocument = useSurfaceDocument()
  const ownerDocument = within ?? surfaceDocument
  const latest = useRef(close); latest.current = close
  useEffect(() => {
    if (!enabled) return
    const stack = escapeStacks.get(ownerDocument) ?? []
    escapeStacks.set(ownerDocument, stack)
    const entry = { current: () => latest.current() }; stack.push(entry)
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && !e.defaultPrevented && stack[stack.length - 1] === entry
        && !ownerDocument.querySelector('.lb-overlay, .picker-overlay')) {
        e.preventDefault(); entry.current()
      }
    }
    const w = ownerDocument.defaultView ?? window
    w.addEventListener('keydown', onKey, true)
    return () => { const i = stack.indexOf(entry); if (i >= 0) stack.splice(i, 1); w.removeEventListener('keydown', onKey, true) }
  }, [ownerDocument, enabled, rank])
}

/** G5 — the panel heartbeat.
 *
 *  An audit of the read endpoints found 18 of 19 call sites fetching ONCE on
 *  mount: open a panel, and whatever it showed at that instant is what it
 *  shows until you close it. Some of those panels display data that changes
 *  while you are looking at it — mail arriving, an agent writing files, disk
 *  filling — and the node inbox had a workaround for exactly this, refetching
 *  when a `pulse` prop changed, which covered turn events and nothing else
 *  (a mail delivery is not a pulse).
 *
 *  Same rule as the tree and the chat: liveness is gated on "this panel is
 *  mounted", which is known locally and cannot be stale — never on a piece of
 *  the data being refreshed. The fetcher is held in a ref so an inline arrow
 *  does not restart the timer on every render; `deps` decides identity.
 */
/**
 * WHAT A POLLED SURFACE KNOWS ABOUT ITS OWN DATA, beyond the data.
 *
 * `usePolled` returns a value or `null`, and a caller cannot tell those two
 * nulls apart: "the first read has not come back yet" and "the first read
 * FAILED" look identical, and a value retained after a later failure looks
 * exactly like a value that was just confirmed. For most panels that is fine —
 * a slightly old list is a slightly old list. For a surface whose whole job is
 * telling the user what is waiting on them it is not: a queue that last read
 * successfully as EMPTY and then goes unreadable says "nothing is waiting" with
 * full confidence, which reads as "nothing needs you" when the truth is
 * "nothing could be read".
 *
 * So the status is published, and the four states are kept distinct rather than
 * collapsed into a boolean:
 *
 *   loading      no value yet, no failure yet — the first read is in flight
 *   unavailable  no value, and the last attempt FAILED. NOT "loading forever":
 *                the surface knows it could not read, and must say so
 *   stale        there IS a value and the last attempt failed, so what is on
 *                screen may no longer be true
 *   (none set)   the last attempt succeeded; the value is current as of `at`
 */
export interface PolledStatus {
  /** the first read for this identity has not come back, and none has failed */
  loading: boolean
  /** the most recent attempt failed, whatever else is true */
  failed: boolean
  /** a value is on screen AND the most recent attempt failed */
  stale: boolean
  /** no value at all AND the most recent attempt failed */
  unavailable: boolean
  /** `Date.now()` of the last SUCCESSFUL read, for an "as of" */
  at: number | null
  /** the last failure's message, for a surface that wants to show why */
  error: string | null
}

const POLL_LOADING: PolledStatus = {
  loading: true, failed: false, stale: false, unavailable: false, at: null, error: null,
}

interface Polled<T> { value: T | null; status: PolledStatus }

/**
 * The one polling implementation. `usePolled` is this with the status dropped,
 * so there is exactly one timer, one livebus subscription and one copy of every
 * value in the app — adding a second poller beside this one would put two
 * fetches and two answers behind every panel that wanted to know it had failed.
 *
 * ⚠ ORDERING IS PART OF THE CONTRACT, and it was not before. Two ticks can be
 * in flight at once — the interval and a livebus bump land together routinely —
 * and the previous implementation wrote whichever RESOLVED last. A slow earlier
 * request could therefore overwrite a newer answer, and nothing said otherwise.
 * Each request now carries a sequence number and a completion older than the
 * last accepted one is dropped, for the STATUS as much as the value: a stale
 * failure must not mark a freshly-succeeded read as stale either.
 *
 * ⚠ AND AN IDENTITY CHANGE INVALIDATES EVERYTHING IN FLIGHT. `deps` is the
 * identity of the thing being fetched (slug, node, folder), so an answer issued
 * for the previous organization is not a late answer about this one — it is an
 * answer about something else. The effect's own `dead` flag already carries
 * that (see below); what is new is that it now covers the STATUS too, so the
 * organization the user left failing cannot mark the one they are in as
 * unreadable.
 */
export function usePolledStatus<T>(
  fetcher: () => Promise<T>, deps: DependencyList, ms = 5000,
  refreshKey: unknown = 0, enabled = true,
): Polled<T> {
  const [state, setState] = useState<Polled<T>>({ value: null, status: POLL_LOADING })
  const ref = useRef(fetcher)
  ref.current = fetcher
  // the ordering counters for the run in flight
  const issued = useRef(0)
  const accepted = useRef(0)
  // ⚠ a DEPS change is an IDENTITY change (new folder, new node, new org) —
  // the previous identity's data must not stay on screen until the new fetch
  // lands (redteam finding, render.test §6.10: a slow fetch left folder A's
  // listing rendered under folder B's path). Reset here, once, rather than
  // per call site — patching one panel recreates the N-writers problem the
  // state review opens with. `refreshKey` is the OTHER kind of restart: same
  // identity, fetch again now (the read-ack bump, 89fecd9) — resetting there
  // would blank the inbox on every mark-read, so it deliberately does not.
  useEffect(() => {
    issued.current = 0
    accepted.current = 0
    setState({ value: null, status: POLL_LOADING })
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [...deps, enabled])
  useEffect(() => {
    if (!enabled) return
    let dead = false
    // ⚠ `dead` IS WHAT INVALIDATES A PRIOR IDENTITY, and no separate generation
    // counter is needed beside it. A deps change re-runs this effect, whose
    // cleanup sets `dead` on the closure every in-flight request of the old
    // identity was issued from — so an answer for the organization the user
    // just left is dropped because it belongs to a dead run, not because a
    // counter says so. A generation guard stood here briefly and was removed:
    // deleting it changed no test, which is the definition of a guard nothing
    // can be seen failing. `seq` is the part `dead` does NOT cover — two ticks
    // inside ONE run, which is the routine interval/livebus overlap.
    const usable = (seq: number) => !dead && seq >= accepted.current
    const tick = () => {
      const seq = ++issued.current
      void ref.current().then(
        (r) => {
          if (!usable(seq)) return
          accepted.current = seq
          setState({
            value: r,
            status: { loading: false, failed: false, stale: false,
              unavailable: false, at: Date.now(), error: null },
          })
        },
        (e: unknown) => {
          if (!usable(seq)) return
          accepted.current = seq
          // the VALUE is retained — a failed refresh does not erase what was
          // last true — and the status is what says it may have moved on
          setState((prev) => ({
            value: prev.value,
            status: { loading: false, failed: true,
              stale: prev.value !== null, unavailable: prev.value === null,
              at: prev.status.at,
              error: e instanceof Error ? e.message : String(e) },
          }))
        })
    }
    tick()
    const t = setInterval(tick, ms)
    // the client's G2 (livebus.ts): every mutation and every ws 'changed'
    // wakes this surface immediately — the interval above is only the
    // fallback for a dropped ws. This is what makes a grant rescinded in
    // one panel disappear from another within a beat instead of a poll
    // interval (user bug 2026-08-14).
    const off = onLiveBump(tick)
    return () => { dead = true; clearInterval(t); off() }
    // the fetcher rides a ref on purpose; `deps` is the identity of the thing
    // being fetched (slug, node, folder), which is what should restart it
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [...deps, ms, refreshKey, enabled])
  return state
}

/** The value-only reader every existing panel uses. Unchanged in signature and
 *  in behaviour: same one implementation, same timer, same reset rule — the
 *  status is simply not returned, so no call site has to migrate. */
export function usePolled<T>(
  fetcher: () => Promise<T>, deps: DependencyList, ms = 5000,
  refreshKey: unknown = 0, enabled = true,
): T | null {
  // eslint-disable-next-line react-hooks/exhaustive-deps
  return usePolledStatus(fetcher, deps, ms, refreshKey, enabled).value
}

/** A NAVIGATION REQUEST, with an identity of its own.
 *
 *  ⚠ AN ID IS NOT A REQUEST. A latch that compares the target id swallows a
 *  second deliberate click on the SAME reference — the reader selects
 *  something else, clicks the reference again, and nothing happens. The latch
 *  still has to exist, or an unrelated poll re-runs the jump and drags them
 *  back. So the request carries a sequence number and the latch compares THAT:
 *  repeats are new requests, repolls are not.
 */
export interface JumpReq { id: string; seq: number }

let jumpSeq = 0

export const jumpTo = (id: string): JumpReq => ({ id, seq: ++jumpSeq })

/** the pair a latch stores, as one comparable string */
export const jumpKey = (id: string | null | undefined,
                        seq: number | null | undefined): string =>
  `${seq ?? ''}|${id ?? ''}`
