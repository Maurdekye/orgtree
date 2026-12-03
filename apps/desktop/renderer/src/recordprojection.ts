import type { OrgListEntry, TreeNode, TreePayload } from './types'
import type { FeedCursor, RecordTable } from './recordfeed'
import type { RuntimeTable, RuntimeValue } from './recordoverlay'
import { hydrateTree } from './archived'
import type { AppFeedState, RegistryOrg } from '../../../../packages/contracts/app-feed'
import { siblingOrder } from './treeorder'

export interface TreeRecordInputs {
  runtime?: RuntimeTable
  netRuntime?: Readonly<RuntimeValue> | null
  favourites?: { tiers?: Record<string, number>; models?: Record<string, unknown> }
  cursor?: FeedCursor
}
export const treeOrgGroups = ['settings', 'tiers', 'cost', 'audit', 'foreground', 'asks',
  'audiences', 'watchdogs', 'inbox_summary', 'org_inbox', 'net', 'work_summary', 'undo'] as const

function header(records: RecordTable): Omit<TreePayload, 'roots'> {
  const rows = records.get('org')
  // The disabled earlier prototype used a single compatibility header.
  if (rows?.has('org')) return rows.get('org') as Omit<TreePayload, 'roots'>
  const top: Record<string, unknown> = {}
  for (const group of treeOrgGroups) {
    const fields = rows?.get(group)
    // A cached snapshot from an older engine has no durable history group.
    if (group === 'undo' && !fields) continue
    if (!fields || typeof fields !== 'object' || Array.isArray(fields))
      throw new Error('Feed snapshot is missing org group: ' + group)
    for (const [key, value] of Object.entries(fields)) {
      if (Object.hasOwn(top, key)) throw new Error('Feed org groups repeat a field: ' + key)
      top[key] = value
    }
  }
  return top as unknown as Omit<TreePayload, 'roots'>
}

/** Bodies are set-independent Python display values. Topology/counts are
 * projected from the DISTINCT held records, including subscription-only seats.
 */
// ⚠ AN UNCHANGED RECORD PROJECTS TO THE SAME NODE OBJECT (4.8.1 perf fix 6). The record store keeps
// each body's object until that record changes, and the runtime overlay keeps each agent's value
// until its next frame; every frame used to project every node afresh anyway, and `shareTree` then
// deep-compared all of them back (treeshare.ts: 5.1% of the user's blocked time, perf check 4.8.0).
// A node is reused only when EVERYTHING it is built from is the same: its body, its overlay value,
// its resolved parent, its held-retired count and each child node. Nothing downstream mutates a
// projected node (hydrateTree, applyPrimedAsks, treeHere and shareTree all copy).
interface Projected { overlay: unknown; parent: string | null; held: number | undefined; children: TreeNode[]; node: TreeNode }
const projected = new WeakMap<object, Projected>()
const sameNodes = (a: readonly TreeNode[], b: readonly TreeNode[]) => a.length === b.length && a.every((n, i) => n === b[i])
const rootsByRecords = new WeakMap<RecordTable, { roots: TreeNode[] }>()
const netCache = new WeakMap<object, { runtime: unknown; out: NonNullable<TreePayload['net']> }>()
const tiersCache = new WeakMap<object, { fav: unknown; out: Record<string, unknown> }>()
const modelsCache = new WeakMap<object, { fav: unknown; out: Record<string, unknown> }>()
const presentByRecords = new WeakMap<RecordTable, string[]>()
const lastPresentByOrg = new Map<string, string[]>()
const PRESENT_ORG_MAX = 32
const EMPTY_MISSING: string[] = Object.freeze([]) as unknown as string[]
const fgByPresent = new WeakMap<object, {
  rev: string
  hidden: number | undefined
  retired: number | undefined
  out: NonNullable<TreePayload['foreground']>
}>()

function mergeRecordObj<T extends Record<string, unknown>>(
  cache: WeakMap<object, { fav: unknown; out: Record<string, unknown> }>,
  fav: T | undefined,
  base: T | undefined,
): T {
  if (!fav && base) return base
  if (fav && !base) return fav
  if (!fav && !base) return {} as T
  const prev = cache.get(base!)
  if (prev && prev.fav === fav) return prev.out as T
  const out = { ...fav, ...base }
  cache.set(base!, { fav, out })
  return out as T
}

function stablePresentIds(records: RecordTable, nodes: ReadonlyMap<string, unknown>, orgKey: string): string[] {
  const cached = presentByRecords.get(records)
  if (cached) return cached
  const ids: string[] = []
  for (const body of nodes.values()) ids.push((body as AgentRecord).id)
  let out = ids
  if (orgKey) {
    const prev = lastPresentByOrg.get(orgKey)
    if (prev && prev.length === ids.length && prev.every((id, i) => id === ids[i])) {
      out = prev
    } else {
      if (lastPresentByOrg.size >= PRESENT_ORG_MAX) {
        const oldest = lastPresentByOrg.keys().next().value
        if (oldest !== undefined) lastPresentByOrg.delete(oldest)
      }
      lastPresentByOrg.set(orgKey, ids)
    }
  }
  presentByRecords.set(records, out)
  return out
}

export function projectTree(records: RecordTable, inputs: TreeRecordInputs = {}): TreePayload {
  const top = header(records)
  const nodes = records.get('agent') ?? new Map()
  agentRecordIds(records)
  const children = new Map<string | null, string[]>()
  const heldRetired = new Map<string | null, number>()
  for (const [id, body] of nodes) {
    const row = body as AgentRecord
    if (!row || typeof row.id !== 'string'
        || !(row.parent_id === null || typeof row.parent_id === 'string'))
      throw new Error('Feed agent is missing its parent link')
    if (!(row.state === 'archived' && row.successor)) {
      const siblings = children.get(row.parent_id) ?? []
      siblings.push(id)
      children.set(row.parent_id, siblings)
    }
    if (row.state === 'archived' && !row.successor)
      heldRetired.set(row.parent_id, (heldRetired.get(row.parent_id) ?? 0) + 1)
  }
  for (const siblings of children.values()) siblings.sort((a, b) => {
    const x = nodes.get(a) as AgentRecord, y = nodes.get(b) as AgentRecord
    return siblingOrder(x, y)
  })
  // Partial sets may have missing parents; cycles among held records are still invalid.
  const checked = new Set<string>()
  for (const id of nodes.keys()) {
    const path = new Set<string>()
    let at: string | null = id
    while (at !== null && nodes.has(at) && !checked.has(at)) {
      if (path.has(at)) throw new Error('Feed tree contains a cycle')
      path.add(at)
      at = (nodes.get(at) as AgentRecord).parent_id
    }
    for (const key of path) checked.add(key)
  }
  const seen = new Set<string>()
  const build = (id: string): TreeNode => {
    if (seen.has(id)) throw new Error('Feed tree contains a cycle or duplicate node')
    const row = nodes.get(id) as AgentRecord | undefined
    if (!row) throw new Error('Feed tree is missing a node')
    seen.add(id)
    const { parent_id: _parent, sibling_order: _order, retired_children_total: total,
      name: _name, ...fields } = row
    const parent = row.parent_id === null ? null : (nodes.get(row.parent_id) as AgentRecord | undefined)?.id ?? null
    const source = inputs.runtime?.get(id)
    const held = total === undefined ? undefined : heldRetired.get(id) ?? 0
    const kids = (children.get(id) ?? []).map(build)
    const last = projected.get(row)
    if (last && last.overlay === source && last.parent === parent && last.held === held && sameNodes(last.children, kids))
      return last.node
    const overlay: Readonly<Record<string, unknown>> = source ?? {}
    const { epoch: _epoch, seq: _seq, ask_linger_visible: linger, ...runtime } = overlay ?? {}
    const node = { ...fields, ...runtime, ...(linger === false ? { ask: null } : {}), parent,
      ui_order: row.ui_order ?? row.sibling_order ?? 0,
      ...(total === undefined ? {} : { hidden_retired_children: hidden(total, held ?? 0) }),
      children: kids } as TreeNode
    projected.set(row, { overlay: source, parent, held, children: kids, node })
    return node
  }
  const builtRoots = (children.get(null) ?? []).map(build)
  const prevRoots = rootsByRecords.get(records)
  const roots = prevRoots && sameNodes(prevRoots.roots, builtRoots) ? prevRoots.roots : builtRoots
  if (!prevRoots || prevRoots.roots !== roots) rootsByRecords.set(records, { roots })
  const { retired_roots_total: total, ...fields } = top as typeof top & { retired_roots_total?: number }
  const groups = records.get('org')?.has('settings')
  let netVal: TreePayload['net'] | undefined
  if (inputs.netRuntime && top.net) {
    const prevNet = netCache.get(top.net)
    if (prevNet && prevNet.runtime === inputs.netRuntime) {
      netVal = prevNet.out
    } else {
      const nextNet = { ...top.net, hubs: top.net.hubs.map(hub => {
        const live = (inputs.netRuntime!.hubs as Record<string, unknown>[]).find(row =>
          row.id === hub.id && row.address === hub.address)
        if (!live) return hub
        const { id: _id, address: _address, ...values } = live
        return { ...hub, ...values }
      }) }
      netCache.set(top.net, { runtime: inputs.netRuntime, out: nextNet })
      netVal = nextNet
    }
  }
  let foregroundVal: TreePayload['foreground'] | undefined
  if (groups) {
    const rev = inputs.cursor
      ? `${inputs.cursor.org_uuid}:${inputs.cursor.incarnation}:${inputs.cursor.rev}` : 'records'
    const orgKey = inputs.cursor?.org_uuid || top.slug || ''
    const present = stablePresentIds(records, nodes, orgKey)
    const hiddenRoots = total === undefined ? undefined : hidden(total, heldRetired.get(null) ?? 0)
    const retiredTotal = (top as typeof top & { retired_total?: number }).retired_total
    const prevFg = fgByPresent.get(present)
    if (prevFg && prevFg.rev === rev && prevFg.hidden === hiddenRoots && prevFg.retired === retiredTotal) {
      foregroundVal = prevFg.out
    } else {
      const nextFg = {
        catalog_revision: rev,
        present,
        missing: EMPTY_MISSING,
        ...(hiddenRoots === undefined ? {} : { hidden_retired_roots: hiddenRoots }),
        retired_total: retiredTotal,
      } as NonNullable<TreePayload['foreground']>
      fgByPresent.set(present, { rev, hidden: hiddenRoots, retired: retiredTotal, out: nextFg })
      foregroundVal = nextFg
    }
  }
  return hydrateTree({ ...fields, roots,
    ...(netVal ? { net: netVal } : {}),
    ...(inputs.favourites ? {
      tiers: mergeRecordObj(tiersCache, inputs.favourites.tiers as Record<string, unknown> | undefined,
        top.tiers as Record<string, unknown> | undefined),
      models: mergeRecordObj(modelsCache, inputs.favourites.models,
        top.models as Record<string, unknown> | undefined),
    } : {}),
    ...(foregroundVal ? { foreground: foregroundVal } : {}),
    ...(inputs.cursor ? { org_rev: inputs.cursor.rev } : {}),
  } as TreePayload)
}

function hidden(total: number, held: number): number {
  if (!Number.isSafeInteger(total) || total < held) throw new Error('Feed retired count disagrees with held records')
  return total - held
}

export function projectOrgs(records: RecordTable, app?: AppFeedState): OrgListEntry[] {
  const rows = [...(records.get('registry_org')?.values() ?? [])]
  if (!app) return rows as OrgListEntry[]
  return (rows as RegistryOrg[]).filter(row => row.state === 'active' || row.state === 'unavailable')
    // this computer's organizations first, then each remote engine's, by name within each
    .sort((a, b) => {
      const ga = a.remote ? '1' + a.remote.tag : '0', gb = b.remote ? '1' + b.remote.tag : '0'
      return ga < gb ? -1 : ga > gb ? 1 : a.slug < b.slug ? -1 : a.slug > b.slug ? 1 : 0
    })
    .map(row => ({ slug: row.slug, name: row.slug, nodes: 0, live: 0, created: null,
      net_slug: null, cost_usd_total: 0,
      ...app.summary(row),
      working: row.state === 'active' ? app.working.get(String(row.org_id))?.value?.working ?? 0 : 0,
      state: row.state, state_reason: row.state_reason, unavailable_step: row.unavailable_step,
      attempts: row.attempts, report_path: row.report_path,
      ...(row.remote ? { remote: row.remote } : {}) }))
}

export type AgentRecord = Omit<TreeNode, 'children'> & { parent_id: string | null; sibling_order?: number
  created?: string; ord?: number; name?: string; retired_children_total?: number; successor?: string | null }
const nameIndexes = new WeakMap<RecordTable, ReadonlyMap<string, string>>()

/** UI nid lookup remains stable through a database-keyed rename. */
export function agentRecordIds(records: RecordTable): ReadonlyMap<string, string> {
  const cached = nameIndexes.get(records)
  if (cached) return cached
  const names = new Map<string, string>()
  for (const [id, body] of records.get('agent') ?? []) {
    const row = body as AgentRecord
    if (!row || typeof row.id !== 'string' || names.has(row.id))
      throw new Error('Feed agent name is invalid or duplicated')
    names.set(row.id, id)
  }
  nameIndexes.set(records, names)
  return names
}

export const recordFeedCapable = (tree: TreePayload | null): boolean =>
  (tree as (TreePayload & { capabilities?: { record_changes_v1?: boolean } }) | null)
    ?.capabilities?.record_changes_v1 === true
