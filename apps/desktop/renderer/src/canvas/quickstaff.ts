import { refreshAgyModels, req } from '../api'
import type { MenuItem } from './contextmenu'
import { DEFAULT_EFFORT_LEVELS, levelName } from './effortlevels'
import { ANTIGRAVITY_TIERS, CODEX_TIERS, MUSE_TIERS, museEffortLevels, orderAntigravityTiers, tierLabel } from './shared'
import { effortLevelsFor, formatLimitWarning, formatLimitWarnings, formatOpWarnings, type LimitWarning, type StaffingAccount } from './staffingoptions'
import { newHirePlacement } from '../hireposition'

export interface QuickStaffModel {
  tier: string
  seat: number
  provider?: string
  efforts: string[]
  version_efforts?: Record<string, string[]> | null
  own_effort?: boolean
  /** ELIGIBLE accounts only; empty for a lane that has no account at all. */
  accounts?: StaffingAccount[]
  /** may the tier be taken without naming an account. */
  default_ok?: boolean
  /** Present when the native sign-in is signed in but at a usage limit. */
  native_limit_warning?: LimitWarning | null
  /** Present when every signed-in candidate for this tier is at its limit. */
  limit_warnings?: LimitWarning[]
  /** ⚠ LEGACY. The backend no longer sends unstaffable models at all, so this
   *  is always null on a current engine. Kept only so an older engine's payload
   *  still types; nothing renders a disabled row from it any more. */
  reason?: string | null
}
export interface QuickStaffPreview {
  mode: 'request' | 'under_assignee' | 'top_level'
  configured_mode: 'request' | 'under_assignee' | 'top_level'
  owner: { node?: string; generation?: number; born?: string }
  fallback: boolean
  disclosure: string
  models: QuickStaffModel[]
  /** how fresh the availability behind `models` is, and whether finding out
   *  failed. Absent from an older engine. */
  availability?: { at: number; stale: boolean; errors: string[] }
}
export const quickStaffPath = (org: string, item: string) =>
  `/api/orgs/${encodeURIComponent(org)}/work-items/${encodeURIComponent(item)}/quick-staff`

const accountLabel = (a: StaffingAccount): string =>
  a.email ? `${a.id} · ${a.email}` : a.label ? `${a.id} · ${a.label}` : a.id

// Shared between every row/surface of one ticket. Keep the same operation id
// on a network retry; a new selection gets its own id. The server also checks
// persisted receipts, so a slow closing menu cannot duplicate a hire.
const operations = new Map<string, { id: string; pending: boolean; completed: boolean }>()
export function quickStaffEntry(org: string, item: string, preview: QuickStaffPreview,
  feedback: (text: string) => void): MenuItem {
  // quick staffing is opening its model choice: re-read agy's model list
  refreshAgyModels()
  const select = async (tier?: string, effort?: string, account?: string) => {
    if (preview.mode !== 'request' && !tier) return
    const body = { mode: preview.mode, configured_mode: preview.configured_mode,
      ...(preview.mode === 'request' ? {} : newHirePlacement()),
      owner: preview.owner, ...(tier ? { tier } : {}), ...(effort ? { effort } : {}),
      ...(account ? { account } : {}) }
    const key = JSON.stringify([org, item, body])
    let op = operations.get(key)
    if (op?.pending || op?.completed) { feedback(op.pending ? 'Staffing is already being submitted.' : 'This staffing action already completed.'); return }
    if (!op) { op = { id: crypto.randomUUID(), pending: false, completed: false }; operations.set(key, op) }
    op.pending = true
    try {
      const result = await req<{ message: string; warnings?: string[]; limit_warning?: LimitWarning | null }>(quickStaffPath(org, item), {
        method: 'POST', headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ ...body, request_id: op.id }),
      })
      op.completed = true
      const warnLines = formatOpWarnings(result)
      feedback(warnLines.length ? `${result.message} ${warnLines.join(' ')}` : result.message)
    } catch (e) { feedback(e instanceof Error ? e.message : String(e)) }
    finally { op.pending = false }
  }
  // An account layer appears only where there is a real choice to make: one
  // eligible account that the tier row would take anyway is not a choice, and
  // an OpenRouter lane has no account at all. In REQUEST mode the tier row
  // sends no account at all — the rows exist only when the "Include account
  // selection when requesting staffing" option put them in the payload, and
  // then even a single account is a real choice: suggest it, or don't.
  const choosableAccounts = (m: QuickStaffModel): StaffingAccount[] => {
    const accounts = m.accounts ?? []
    if (preview.mode === 'request') return accounts
    return accounts.length && !(accounts.length === 1 && m.default_ok !== false) ? accounts : []
  }
  // a Muse login is listed under a level only when its own row of the model
  // takes it (`efforts` per account; absent: every level, as before)
  const accountRows = (m: QuickStaffModel, effort?: string): MenuItem[] =>
    choosableAccounts(m).filter(a => !effort || !a.efforts || a.efforts.includes(effort)).map(a => {
      const warn = a.limit_warning ? formatLimitWarning(a.limit_warning) : null
      const baseTitle = preview.mode === 'request' ? `suggest ${a.value}` : `staff on ${a.value}`
      return {
        label: accountLabel(a),
        warning: Boolean(warn) || undefined,
        // a request carries the account as a suggestion; the assignee decides
        title: warn ? `${baseTitle} — ${warn}` : baseTitle,
        onSelect: () => { void select(m.tier, effort, a.value) },
      }
    })
  // ⚠ NO DISABLED ROWS (user ruling 2026-09-15). The old menu rendered every
  // tier in the organization and greyed out the ones that could not be staffed
  // — the list in image-118.png. A disabled row is still an offer, so the
  // backend omits them and there is nothing here to grey out.
  const antigravityModels = preview.models.filter(m => ANTIGRAVITY_TIERS.includes(m.tier))
  const antigravityByTier = new Map(antigravityModels.map(m => [m.tier, m]))
  const orderedAntigravity = orderAntigravityTiers(
    antigravityModels.map(m => m.tier),
    tier => antigravityByTier.get(tier)?.seat ?? 0,
    'desc',
  ).map(tier => antigravityByTier.get(tier)!)
  let nextAntigravity = 0
  const models: MenuItem[] = preview.models.map(m => {
    if (ANTIGRAVITY_TIERS.includes(m.tier)) {
      const ordered = orderedAntigravity[nextAntigravity]
      if (ordered !== undefined) {
        m = ordered
        nextAntigravity += 1
      }
    }
    // tier ▸ EFFORT ▸ account (user ruling 2026-09-15): the account is the last
    // thing chosen, never the layer directly under the model. Where a tier has
    // no effort to choose at all the accounts sit under it directly, because
    // dropping them would remove the choice rather than move it.
    // a Muse tier's levels differ by login: one taken without naming an
    // account must be one the signed-in login's row of the model takes
    const ownLevels = MUSE_TIERS.includes(m.tier) ? museEffortLevels(m.tier, null, null) : undefined
    // Every Codex model has levels; an empty list means unknown (not "no effort setting"),
    // so fall back to the standard five (never Persistent), matching `effortLevelsFor`.
    const provider = m.provider ?? (CODEX_TIERS.includes(m.tier) ? 'openai' : undefined)
    const efforts = effortLevelsFor({ efforts: m.efforts, version_efforts: m.version_efforts, provider }) ?? DEFAULT_EFFORT_LEVELS
    const children: MenuItem[] = efforts.length
      ? efforts.map(e => {
          const accounts = accountRows(m, e)
          return {
            label: levelName(e, m.own_effort),
            // Same rule as the tier row below: an effort taken without naming an
            // account means the account a plain hire would pick, so it closes
            // exactly when that account cannot run the tier.
            actionDisabled: m.default_ok === false || (ownLevels !== undefined && !ownLevels.includes(e)),
            onSelect: () => { void select(m.tier, e) },
            ...(accounts.length ? { children: accounts } : {}),
          }
        })
      : accountRows(m)
    const tierWarnList = m.limit_warnings?.length
      ? m.limit_warnings
      : (m.native_limit_warning && !(m.accounts ?? []).some(a => !a.limit_warning) ? [m.native_limit_warning] : null)
    const tierWarn = formatLimitWarnings(tierWarnList)
    return {
      label: tierLabel(m.tier),
      warning: Boolean(tierWarn) || undefined,
      title: tierWarn ? `${m.seat} credits for the seat — ${tierWarn}` : `${m.seat} credits for the seat`,
      // The tier itself is selectable only when the account a plain hire would
      // pick can actually run it. When it cannot, the tier is still OFFERED —
      // one of its accounts can run it — but the choice of which account is the
      // user's balancing rule to make, not this menu's to guess.
      actionDisabled: m.default_ok === false,
      onSelect: () => { void select(m.tier) },
      ...(children.length ? { children } : {}),
    }
  })
  const trouble = preview.availability?.errors ?? []
  const empty: MenuItem[] = [{
    // "could not find out" and "there is nothing" are different answers and
    // must not look alike — the first one is retryable and says so.
    label: trouble.length ? 'Staffing options could not be loaded' : 'No models available',
    title: trouble.join('; ') || 'nothing signed in can run a model in this organization right now',
    description: trouble.join('; ') || undefined,
    disabled: true, onSelect: () => {},
  }]
  return { label: 'Staff…', title: preview.disclosure, description: preview.disclosure,
    actionDisabled: preview.mode !== 'request', onSelect: () => { void select() },
    children: models.length ? models : empty,
  }
}
