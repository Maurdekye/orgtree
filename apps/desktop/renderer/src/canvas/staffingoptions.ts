// canvas/staffingoptions.ts — THE renderer's one warm staffing source.
//
// ⚠ THE DEFECT THIS EXISTS FOR (user report 2026-09-15, image-118.png).
// `Staff…` fired its first request when the context menu opened, and behind
// that request the backend ran provider discovery and a live GET to
// openrouter.ai. The menu could not appear until all of it returned. The user's
// ruling widened it past that one menu: NO staffing surface may begin its first
// availability load when it is opened, and every one of them reads the same
// already-loaded answer.
//
// TWO LAYERS, because the data has two shapes.
//
//   * ORG-LEVEL availability — which tiers can be staffed at all, on which
//     accounts, at which efforts. It is the expensive half (it is what runs the
//     network), it is identical for every ticket and every chooser, and it is
//     fetched ONCE when the organization loads. Every staffing surface reads
//     it: the context menus, the hire modal's model and account selects, the
//     effort selects.
//   * PER-TICKET staffing context — where one ticket would be staffed and
//     whether its own hire would be refused. Cheap, and unshareable because it
//     is about one ticket. It is prefetched when a docket row is hovered or
//     focused, which is strictly before the right-click that opens its menu, so
//     the menu consumes a request already in flight or already answered instead
//     of starting one.
//
// SINGLE FLIGHT IS THE POINT, NOT AN OPTIMISATION. A docket of forty rows, a
// hover crossing six of them and an org-level load in progress must produce ONE
// org-level request. Everything here is keyed by the REQUEST PATH and returns
// the same promise while it is in flight, so "prefetch, then open" and "open
// cold" converge on one network call rather than two.
import { useSyncExternalStore } from 'react'
import { req } from '../api'
import { fmtWhen } from '../timefmt'
import { DEFAULT_EFFORT_LEVELS, OPENROUTER_OPENCODE_LEVELS, OWN_SERVER_LEVELS } from './effortlevels'
import { isLangServerTier, isOpenRouterTier } from './shared'

export interface LimitWarning {
  account: string
  window?: string | null
  percent?: number | null
  resets_at?: string | null
  source?: string | null
  detail?: string | null
}

export interface StaffingAccount {
  /** what a staffing call submits: a managed id, or `provider/primary`. */
  value: string
  /** what a surface prints: the id, or `default` for the ambient login. */
  id: string
  provider: string
  ambient: boolean
  email?: string | null
  /** an OpenRouter key's name (it has no email) */
  label?: string | null
  /** `apikey` for a metered key, `subscription` otherwise (absent on an old
   *  backend) */
  kind?: 'subscription' | 'apikey'
  /** a Muse login only: the levels the tier's model takes on THIS login, by
   *  its own catalog row (the tier's `efforts` are every level some login takes) */
  efforts?: string[]
  /** Present when this signed-in account is currently at a usage limit for this
   *  tier; hiring still goes through, with a warning (user 2026-12-08). */
  limit_warning?: LimitWarning | null
}
export interface StaffingTier {
  tier: string
  seat: number
  provider?: string
  efforts: string[]
  /** A Codex tier's levels by version key (each version's own model; Astra 6.3 alone has Persistent) */
  version_efforts?: Record<string, string[]> | null
  /** a new hire takes only a level picked for it, never the organization's default */
  own_effort?: boolean
  /** Signed-in eligible accounts (accounts with room first, then limited
   *  accounts by soonest reset). Empty means this lane has no registered account
   *  rows (native-only or OpenRouter routed key). */
  accounts: StaffingAccount[]
  /** may the tier be chosen WITHOUT naming an account — true when the native
   *  sign-in is signed in (even if currently at its usage limit). */
  default_ok: boolean
  /** Native login's strict usage-room gate, kept false when native is at its
   *  limit (used by switch_model / DeskModelButton and key-only checks). */
  native_ok?: boolean
  /** Present when the native sign-in is signed in but at a usage limit. */
  native_limit_warning?: LimitWarning | null
  /** Structured limit warnings for this tier when every signed-in candidate is
   *  at its limit (account IDs only, never emails). */
  limit_warnings?: LimitWarning[]
  /** Who a hire of this tier should name, accounts with room first, then
   *  limited accounts by soonest reset; never a metered key. */
  by_room?: string[]
}
export interface StaffingOptions {
  tiers: StaffingTier[]
  /** Legacy field: always empty on 4.10.1+ engines (at-limit hires stay enabled
   *  with warnings instead of disabling). Kept for older engines. */
  spent?: string[]
  /** Map of tier -> structured limit warnings when every signed-in account for
   *  that tier is at its limit (account IDs only, never emails). */
  limit_warnings?: Record<string, LimitWarning[]>
  at: number
  stale: boolean
  /** non-empty means COULD NOT FIND OUT, which is not the same as "nothing is
   *  available" and must never be rendered as an empty list. */
  errors: string[]
  loading: boolean
  generation: number
}

export const staffingOptionsPath = (org: string) =>
  `/api/orgs/${encodeURIComponent(org)}/staffing-options`

/** How long an answer is reused before the next reader refetches. The BACKEND
 *  holds the real cache and its invalidation; this only stops the renderer
 *  re-asking on every hover. */
export const REUSE_MS = 20_000

interface Entry { value?: unknown; error?: Error; inflight?: Promise<unknown>; at: number }

// TIER LIMIT WARNINGS (user ruling 2026-12-08): hiring stays enabled even when
// every signed-in account is at its limit; instead of greying the tile, every
// hire surface warns with account ID(s), window, percent, and local reset time.
// Kept from the window's latest non-loading staffing answer, and cleared when
// switching organizations (stale/late answers for left or superseded requests
// are ignored).
let spent: string[] = []
let tierWarnings: Record<string, LimitWarning[]> = {}
let tierWarningsKey = ''
const spentSubs = new Set<() => void>()
const notifyState = (): void => {
  for (const fn of [...spentSubs]) fn()
}
const normalizeWarning = (raw: unknown): LimitWarning | null => {
  if (!raw || typeof raw !== 'object') return null
  const r = raw as Record<string, unknown>
  if (typeof r.account !== 'string' || !r.account.trim()) return null
  return {
    account: r.account.trim(),
    window: typeof r.window === 'string' && r.window.trim() ? r.window.trim() : null,
    percent: typeof r.percent === 'number' && Number.isFinite(r.percent) ? r.percent : null,
    resets_at: typeof r.resets_at === 'string' && r.resets_at.trim() ? r.resets_at.trim() : null,
    source: typeof r.source === 'string' ? r.source : null,
    detail: typeof r.detail === 'string' && r.detail.trim() ? r.detail.trim() : null,
  }
}
const spentOf = (answer: Partial<StaffingOptions> | null | undefined): string[] =>
  Array.isArray(answer?.spent) ? answer.spent.filter((t): t is string => typeof t === 'string')
    : (answer?.tiers ?? []).filter((row) => row?.native_ok === false && !(row.accounts ?? []).some((a) => !a.ambient))
        .map((row) => row.tier)
const tierWarningsOf = (answer: Partial<StaffingOptions> | null | undefined): Record<string, LimitWarning[]> => {
  const out: Record<string, LimitWarning[]> = {}
  const top = answer?.limit_warnings
  if (top && typeof top === 'object') {
    for (const [tier, list] of Object.entries(top)) {
      if (!Array.isArray(list)) continue
      const parsed = list.map(normalizeWarning).filter((w): w is LimitWarning => w !== null)
      if (parsed.length) out[tier] = parsed
    }
  }
  for (const row of answer?.tiers ?? []) {
    if (!row || typeof row.tier !== 'string' || out[row.tier]) continue
    if (Array.isArray(row.limit_warnings) && row.limit_warnings.length) {
      const parsed = row.limit_warnings.map(normalizeWarning).filter((w): w is LimitWarning => w !== null)
      if (parsed.length) out[row.tier] = parsed
    }
  }
  // Legacy engine compatibility (pre-4.10.1 engines emitting `spent` or
  // `native_ok: false` with no non-ambient accounts): convert to a warning so
  // hiring stays enabled rather than disabling tiles.
  for (const tier of spentOf(answer)) {
    if (!out[tier]) {
      out[tier] = [{ account: 'signed-in account', detail: 'every signed-in account is at its limit' }]
    }
  }
  return out
}
const setStaffingLimitState = (nextSpent: string[], nextWarnings: Record<string, LimitWarning[]>): void => {
  const nextKey = JSON.stringify(nextWarnings)
  const spentSame = nextSpent.join(',') === spent.join(',')
  const warnSame = nextKey === tierWarningsKey
  if (spentSame && warnSame) return
  spent = nextSpent
  tierWarnings = nextWarnings
  tierWarningsKey = nextKey
  notifyState()
}
/** Format one structured limit warning for UI display, rendering any reset
 *  instant in the user's local timezone (never raw UTC). */
export const formatLimitWarning = (w: LimitWarning): string => {
  if (w.detail) return `${w.account}: ${w.detail}`
  const when = w.resets_at ? fmtWhen(w.resets_at) : ''
  const resetPart = when ? ` (resets ${when})` : ''
  const pct = typeof w.percent === 'number' && Number.isFinite(w.percent) ? `${Math.round(w.percent)}%` : ''
  const win = w.window?.trim() ?? ''
  if (win && pct) return `${w.account} is at ${pct} on ${win}${resetPart}`
  if (pct) return `${w.account} is at ${pct}${resetPart}`
  if (win) return `${w.account} is at its ${win} limit${resetPart}`
  return `${w.account} is at its usage limit${resetPart}`
}
/** Format a tier's all-limited warning list for tooltips and inline notices. */
export const formatLimitWarnings = (list: readonly LimitWarning[] | null | undefined): string | null => {
  if (!list || !list.length) return null
  const seen = new Set<string>()
  const unique: LimitWarning[] = []
  for (const w of list) {
    if (!w?.account || seen.has(w.account)) continue
    seen.add(w.account)
    unique.push(w)
  }
  if (!unique.length) return null
  const body = unique.map(formatLimitWarning).join('; ')
  const lead = unique.length > 1 ? `Every signed-in account is at its limit: ${body}` : body
  return `${lead}. Hiring still works; it will wait if refused.`
}
/** Localize warnings on an operation reply (hire/rehire/quick-staff) so any
 *  structured `limit_warning` reset renders in the user's local timezone. */
export const formatOpWarnings = (r: { warnings?: string[]; limit_warning?: LimitWarning | null } | null | undefined): string[] => {
  if (!r) return []
  const lw = r.limit_warning ? normalizeWarning(r.limit_warning) : null
  const raw = Array.isArray(r.warnings) ? r.warnings.filter((s): s is string => typeof s === 'string' && s.length > 0) : []
  if (!lw) return raw
  const formatted = `${formatLimitWarning(lw)}. It will wait until capacity returns if refused.`
  let replaced = false
  const out = raw.map((line) => {
    if (!replaced && line.includes(lw.account) && (lw.resets_at ? line.includes(lw.resets_at) : /limit|at \d+%/i.test(line))) {
      replaced = true
      return formatted
    }
    return line
  })
  if (!replaced) out.push(formatted)
  return out
}
export const spentHireTiers = (): readonly string[] => spent
export const hireTierSpent = (tier: string): boolean => spent.includes(tier)
export const hireTierLimitWarnings = (tier: string): readonly LimitWarning[] => tierWarnings[tier] ?? []
const subscribeSpent = (fn: () => void): (() => void) => {
  spentSubs.add(fn)
  return () => { spentSubs.delete(fn) }
}
const spentKey = (): string => `${spent.join(',')}|${tierWarningsKey}`
/** Re-render when the limit-warning or spent state changes. */
export const useSpentHireTiers = (): string => useSyncExternalStore(subscribeSpent, spentKey)
export const useHireTierLimitWarnings = useSpentHireTiers
const held = new Map<string, Entry>()
/** how many network requests each path has actually caused. The pack's
 *  "opening the menu starts no second request" is only checkable if something
 *  counts, and counting here counts the real thing rather than a stand-in. */
const requests = new Map<string, number>()

function load<T>(path: string): Promise<T> {
  const entry = held.get(path)
  // ⚠ IN-FLIGHT FIRST, always. This is the clause that makes "prefetch, then
  // open" one request instead of two: the open finds the prefetch's own promise
  // and waits on it.
  if (entry?.inflight) return entry.inflight as Promise<T>
  if (entry && entry.value !== undefined && Date.now() - entry.at < REUSE_MS) {
    return Promise.resolve(entry.value as T)
  }
  const next: Entry = { ...(entry ?? {}), at: Date.now() }
  requests.set(path, (requests.get(path) ?? 0) + 1)
  next.inflight = req<T>(path).then(value => {
    // an answer given while the engine was still checking sign-ins is held
    // (a surface can say so) but never reused: the next reader asks again
    const checking = (value as { loading?: boolean } | null)?.loading === true
    next.value = value; next.error = undefined; next.at = checking ? 0 : Date.now()
    // only the answer that is still the one held: one that arrives after its
    // organization was left, or after the same one was asked again, is nobody's
    if (path.endsWith('/staffing-options') && !checking && held.get(path) === next) {
      const ans = value as Partial<StaffingOptions> | null
      setStaffingLimitState(spentOf(ans), tierWarningsOf(ans))
    }
    return value
  }).catch((e: Error) => {
    // A failure does NOT erase a previous good answer — a menu with a recent
    // valid list beats a menu with none, and `stale`/`errors` is how the
    // surface says which it has. It does clear the in-flight promise, so a
    // retry is a real retry.
    next.error = e
    if (next.value !== undefined) return next.value
    throw e
  }).finally(() => { next.inflight = undefined }) as Promise<unknown>
  held.set(path, next)
  return next.inflight as Promise<T>
}

/** Begin loading this organization's staffing availability NOW. Call it when
 *  the org loads — never from a menu's open handler. Safe to call repeatedly:
 *  it hands back the one in-flight promise rather than starting another. */
export function prefetchStaffingOptions(org: string): Promise<StaffingOptions> {
  return load<StaffingOptions>(staffingOptionsPath(org))
}

/** The availability every chooser renders from. The same call as the prefetch,
 *  named separately so a reading site says what it means. */
export const staffingOptions = prefetchStaffingOptions

/** The already-resolved answer, or undefined. A surface that can render
 *  synchronously reads this and never awaits at all. */
export function peekStaffingOptions(org: string): StaffingOptions | undefined {
  return held.get(staffingOptionsPath(org))?.value as StaffingOptions | undefined
}

/** The effort levels `tier` really supports, from the staffing options the org
 *  already loaded (the engine's per-tier `efforts`): `[]` = the model has no
 *  effort setting at all, undefined = not known (not loaded yet, or the tier is not
 *  offered here), in which case the bar shows every level. */
export function tierEffortLevels(org: string, tier: string | undefined | null, version?: string | null): string[] | undefined {
  if (!tier) return undefined
  return effortLevelsFor(peekStaffingOptions(org)?.tiers?.find((t) => t.tier === tier), version)
}

/** The harness a seat's thinking level goes by: the one its next turn runs on, which can already differ from its
 *  session's (its server, its key or the seat itself was given another). */
export const seatHarness = (node: { next_harness?: string | null; native_tool_harness?: string | null } | undefined | null): string | null =>
  node?.next_harness ?? node?.native_tool_harness ?? null

/** `tierEffortLevels` for a seat whose harness is known: a model of the user's own server takes a level only while
 *  OpenCode runs it, and a seat can have a harness of its own. */
export function seatEffortLevels(org: string, tier: string | undefined | null, version?: string | null,
  harness?: string | null): string[] | undefined {
  if (tier && harness && isLangServerTier(tier)) return harness === 'opencode' ? [...OWN_SERVER_LEVELS] : []
  if (tier && harness && isOpenRouterTier(tier)) return [...(harness === 'opencode' ? OPENROUTER_OPENCODE_LEVELS : DEFAULT_EFFORT_LEVELS)]
  return tierEffortLevels(org, tier, version)
}

/** Whether an agent on `tier` takes only the level picked on it, never the organization's default (the engine's
 *  `providers::own_effort_only`). Without a harness: what a new hire gets, as the staffing options say. */
export function ownEffort(org: string, tier: string | undefined | null, harness?: string | null): boolean {
  if (!tier) return false
  if (isLangServerTier(tier)) return true
  if (!isOpenRouterTier(tier)) return false
  return harness ? harness === 'opencode' : peekStaffingOptions(org)?.tiers?.find((t) => t.tier === tier)?.own_effort === true
}

/** A tier row's levels for the version a seat runs or a picker names: empty
 *  = latest, the tier's own; a pinned version, its own list where the engine
 *  gives one (Codex), else the tier's without Persistent, which only a model
 *  known to list it offers (Astra 6.3; user 2026-12-12). Every Codex model has
 *  levels, so a Codex row's empty list means not known (a Codex too old to list
 *  the model, or no data), never "no effort setting" (user 2026-12-12). */
export function effortLevelsFor(row: Pick<StaffingTier, 'efforts' | 'version_efforts' | 'provider'> | undefined,
  version?: string | null): string[] | undefined {
  if (!row) return undefined
  const levels = !version ? row.efforts
    : row.version_efforts?.[version] ?? row.efforts?.filter((l) => l !== 'persistent')
  return row.provider === 'openai' && !levels?.length ? undefined : levels
}

/** Begin loading ONE ticket's staffing context, from a docket row's hover or
 *  focus — before the right-click that opens its menu. */
export function prefetchQuickStaff<T>(path: string): Promise<T> {
  return load<T>(path)
}

/** One ticket's already-held staffing context, however old, or undefined.
 *
 *  ⚠ THE MENU READS THIS AND NEVER AWAITS (user ruling 2026-09-15, measured on
 *  beta.5: `Staff…` still showed "Loading current staffing choices…" when it
 *  opened). Held-and-aged beats awaited-and-current here for the same reason
 *  the backend's own cache says a warm read never blocks: a refresh runs behind
 *  the reader, and the staffing DOOR re-checks its own snapshot before it
 *  creates anything, so the worst an aged menu can do is offer a click that is
 *  then refused with a reason. */
export function peekQuickStaff<T>(path: string): T | undefined {
  return held.get(path)?.value as T | undefined
}

/** ⚠ HOW MANY WARM-UPS RUN AT ONCE. One, deliberately. Each of these is a
 *  request the backend answers under its document lock, so firing a docket's
 *  worth of them together would make the app's other calls queue behind the
 *  whole batch — trading a slow menu for a slow everything. Serialised, the
 *  work is invisible and the rows come ready in the order they were drawn. */
const WARM_AT_ONCE = 1
const pendingWarm: string[] = []
let warming = 0

/** Warm ONE ticket's staffing context in the background, from the row's own
 *  mount — that is, as part of the docket appearing, strictly before any
 *  hover and long before any right-click.
 *
 *  Nothing is queued twice: a path that has been asked for at all (in flight,
 *  answered, or failed) is already held, and rows re-render constantly. */
export function queueStaffingWarm(path: string): void {
  if (held.has(path) || pendingWarm.includes(path)) return
  pendingWarm.push(path)
  pumpWarm()
}

function pumpWarm(): void {
  while (warming < WARM_AT_ONCE && pendingWarm.length) {
    const path = pendingWarm.shift()!
    warming += 1
    load(path).catch(() => {}).finally(() => { warming -= 1; pumpWarm() })
  }
}

/** Ask the backend to refresh, then re-read: the recoverable state's retry. It
 *  never blocks a menu, because the backend marks its snapshot stale and warms
 *  behind the call instead of holding it open. */
export function retryStaffingOptions(org: string): Promise<StaffingOptions> {
  const path = staffingOptionsPath(org)
  held.delete(path)
  return req<unknown>(`${path}/refresh`, { method: 'POST' })
    .catch(() => undefined)
    .then(() => prefetchStaffingOptions(org))
}

/** Drop what is held (for one org, or everything). Called when the renderer
 *  learns availability moved — an account added or removed, a sign-in, a
 *  provider toggle — so the next read gets the backend's fresh answer. */
export function invalidateStaffingOptions(org?: string): void {
  if (org === undefined) { held.clear(); setStaffingLimitState([], {}); return }
  const prefix = `/api/orgs/${encodeURIComponent(org)}/`
  for (const key of [...held.keys()]) {
    if (key.startsWith(prefix)) held.delete(key)
  }
}

/** What the regression pack asserts on, and what a surface reads to explain
 *  itself. `requests` is the count of real network calls this path has caused. */
export function staffingOptionsState(org: string): {
  loaded: boolean; loading: boolean; failed: boolean; requests: number
} {
  const path = staffingOptionsPath(org)
  const entry = held.get(path)
  return {
    loaded: entry?.value !== undefined,
    loading: !!entry?.inflight,
    failed: !!entry?.error && entry?.value === undefined,
    requests: requests.get(path) ?? 0,
  }
}

export function requestCount(path: string): number {
  return requests.get(path) ?? 0
}

export function resetStaffingOptionsForTests(): void {
  held.clear(); requests.clear(); pendingWarm.length = 0; warming = 0; setStaffingLimitState([], {})
}
