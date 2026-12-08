import { isTopLevel, type CanvasNode } from './canvas/shared'
import type { LimitWarning, StaffingOptions, StaffingTier } from './canvas/staffingoptions'
import type { TreePayload } from './types'

/** Mirror the user's hire credit cascade, including transparent projects and the top grant cap. */
function fitsCredits(seat: number, tree: TreePayload, nodes: Map<string, CanvasNode>, superior: string | null): boolean {
  const cap = tree.max_top_grant == null ? 1000 : tree.max_top_grant > 0 ? tree.max_top_grant : Infinity
  if (isTopLevel({parent: superior}, nodes)) return (tree.default_top_grant ?? 50) <= cap
  const chain: CanvasNode[] = []
  const seen = new Set<string>()
  let id: string | null = superior
  while (id) {
    if (seen.has(id)) return false
    seen.add(id)
    const node = nodes.get(id)
    if (!node) return false
    chain.push(node)
    id = node.parent ?? null
  }
  let need = seat
  for (let i = 0; i < chain.length; i++) {
    const node = chain[i]!
    if (node.kind === 'project') continue
    const free = node.free ?? 0
    if (free + 1e-9 >= need) return true
    if (tree.cascade_hire === false) return false
    need = Math.ceil(need - free)
    if (chain.slice(i + 1).every(n => n.kind === 'project') && (node.grant ?? 0) + need > cap + 1e-9) return false
  }
  return true
}

export type QuickChatChoice = { row: StaffingTier; account?: string; limitWarning?: LimitWarning }

/** Use the hire picker's model/account availability, retaining the account that makes a choice runnable.
 *  When every signed-in account is at its limit, Quick chat still keeps the tier hireable (picking
 *  soonest reset via `by_room` and carrying `limitWarning` for the UI; user 2026-12-08). */
export function quickChatChoices(availability: StaffingOptions | null, tree: TreePayload,
  nodes: Map<string, CanvasNode>, superior: string | null): QuickChatChoice[] {
  if (!availability || availability.loading || !Array.isArray(availability.tiers)) return []
  return availability.tiers.flatMap(row => {
    // Startup/error responses and partial rows are not evidence that a model can be hired.
    if (!row || typeof row.tier !== 'string' || !row.tier || !Number.isFinite(row.seat) || row.seat < 0
      || !Array.isArray(row.efforts) || !row.efforts.every(effort => typeof effort === 'string')
      || !Array.isArray(row.accounts) || !row.accounts.every(account => account && typeof account.value === 'string'
        && account.value.length > 0 && (account.efforts === undefined
          || (Array.isArray(account.efforts) && account.efforts.every(effort => typeof effort === 'string'))))) return []
    if (!fitsCredits(row.seat, tree, nodes, superior)) return []
    const own = row.provider ? `${row.provider}/primary` : ''
    const native = (row.native_ok ?? row.default_ok) === true
    const nonKey = (a: StaffingTier['accounts'][number]) => a.kind !== 'apikey' || row.provider === 'openrouter'
    const configured = row.accounts.find(account => account.value === tree.default_account)
    if (configured && !configured.limit_warning) return [{ row, account: configured.value }]
    // With no named default, a runnable native/automatically balanced lane keeps the ordinary hire path.
    if (native && !tree.default_account) return [{ row }]
    // Prefer an account with room (following engine `by_room` order when present); never auto-pick a metered key.
    const rankedRoom = (row.by_room ?? [])
      .map(id => row.accounts.find(a => a.value === id && nonKey(a) && !a.limit_warning))
      .find(Boolean)
    const alternative = rankedRoom ?? row.accounts.find(account => nonKey(account) && !account.limit_warning)
    if (alternative) return [{ row, account: alternative.value }]
    // Explicit primary prevents an ineligible org default from replacing the eligible native login.
    if (native) return [{ row, ...(own && tree.default_account ? { account: own } : {}) }]

    // All signed-in non-key accounts (and/or native login) are currently at a limit: keep hireable with warning.
    for (const id of row.by_room ?? []) {
      if (own && id === own && row.native_limit_warning) {
        return [{ row, ...(tree.default_account ? { account: own } : {}), limitWarning: row.native_limit_warning }]
      }
      const match = row.accounts.find(a => a.value === id && nonKey(a))
      if (match) {
        const lw = match.limit_warning ?? row.limit_warnings?.[0]
        return [{ row, account: match.value, ...(lw ? { limitWarning: lw } : {}) }]
      }
    }
    const limitedAlt = row.accounts.find(account => nonKey(account) && account.limit_warning)
    if (limitedAlt?.limit_warning) return [{ row, account: limitedAlt.value, limitWarning: limitedAlt.limit_warning }]
    if (row.native_limit_warning) {
      return [{ row, ...(own && tree.default_account ? { account: own } : {}), limitWarning: row.native_limit_warning }]
    }
    if (configured?.limit_warning) return [{ row, account: configured.value, limitWarning: configured.limit_warning }]
    return []
  })
}
