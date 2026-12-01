// treereuse.test.ts — an unchanged record projects to the SAME node object (4.8.1 perf fix 6).
//
// Every feed frame projected every node afresh, and hydrateTree copied every node again (its
// `children === n.children` check never held after a `.map`), so shareTree had to deep-compare the
// whole tree back each frame (treeshare.ts: 5.1% of the user's blocked time, perf check 4.8.0).
// ANTI-VACUITY: each test also changes ONE record and asserts that node (and its ancestors) are new
// objects carrying the new value, so "the same object" is never just "nothing was recomputed".
//
// Run:  node tests/run.mjs treereuse

import test from 'node:test'
import assert from 'node:assert/strict'
import { RecordStore } from '../src/recordstore'
import { RecordOverlay } from '../src/recordoverlay'
import type { AgentRuntime } from '../src/recordoverlay'
import { projectTree, treeOrgGroups } from '../src/recordprojection'
import { hydrateTree } from '../src/archived'
import type { TreeNode, TreePayload } from '../src/types'

const org = treeOrgGroups.map(id => ({ entity: 'org', id, body: id === 'settings' ? { slug: 'org' } : {}, set: 'shared' }))
const agent = (key: string, id: string, parent: string | null, extra: Record<string, unknown> = {}) =>
  ({ entity: 'agent', id: key, body: { id, parent_id: parent, state: 'live', ui_order: Number(key), created: '', ord: 0, ...extra }, set: 'shared' })
const byId = (t: TreePayload) => {
  const out = new Map<string, TreeNode>()
  const walk = (n: TreeNode) => { out.set(n.id, n); n.children.forEach(walk) }
  t.roots.forEach(walk)
  return out
}

test('TR1 projecting unchanged records twice returns the same node objects; a changed record renews its node and ancestors only', () => {
  const s1 = new RecordStore().change([...org, agent('1', 'boss', null), agent('2', 'kid', '1', { title: 'a' }), agent('3', 'other', '1')] as never)
  const a = byId(projectTree(s1.records)), b = byId(projectTree(s1.records))
  for (const id of ['boss', 'kid', 'other']) assert.equal(b.get(id), a.get(id), `${id} was projected afresh from an unchanged record`)
  const s2 = s1.change([agent('2', 'kid', '1', { title: 'b' })] as never)
  const c = byId(projectTree(s2.records))
  assert.notEqual(c.get('kid'), b.get('kid'), 'the changed record renews its node')
  assert.equal(c.get('kid')!.title, 'b', 'and the new node carries the new value')
  assert.notEqual(c.get('boss'), b.get('boss'), 'its ancestor renews (new children)')
  assert.equal(c.get('other'), b.get('other'), 'a sibling with an unchanged record keeps its object')
})

test('TR2 a runtime overlay change renews only that node', () => {
  const identity = { org_uuid: 'org', incarnation: 'first' }
  const frame = (seq: number, full: boolean, agents: Record<string, Record<string, unknown>>): AgentRuntime =>
    ({ type: 'agent_runtime', ...identity, epoch: 'host', seq, full, agents: Object.fromEntries(Object.entries(agents).map(([k, v]) => [k, { epoch: 'host', seq, ...v }])) }) as AgentRuntime
  const s = new RecordStore().change([...org, agent('1', 'boss', null), agent('2', 'kid', '1'), agent('3', 'other', '1')] as never)
  const live1 = new RecordOverlay(identity).receive(frame(1, true, { 2: { busy: false }, 3: { busy: false } }), true)
  const a = byId(projectTree(s.records, { runtime: live1.values }))
  const live2 = live1.receive(frame(2, false, { 2: { busy: true } }))
  const b = byId(projectTree(s.records, { runtime: live2.values }))
  assert.equal(b.get('kid')!.busy, true, 'the overlay change reached the node')
  assert.notEqual(b.get('kid'), a.get('kid'))
  assert.equal(b.get('other'), a.get('other'), 'a node whose overlay value did not change keeps its object')
})

test('TR3 hydrateTree keeps unchanged nodes, including archived summaries, as the same objects', () => {
  const leaf = { id: 'kid', children: [] } as unknown as TreeNode
  const summary = { id: 'gone', detail: false, title: 'gone', children: [] } as unknown as TreeNode
  const boss = { id: 'boss', children: [leaf, summary] } as unknown as TreeNode
  const defaults = { charter: '(omitted)' }
  const tree = { slug: 'org', roots: [boss], archived_defaults: defaults } as unknown as TreePayload
  const a = byId(hydrateTree(tree)), b = byId(hydrateTree(tree))
  assert.equal(a.get('kid'), leaf, 'a full node with unchanged children is the input object itself')
  assert.equal(b.get('gone'), a.get('gone'), 'a summary hydrates to the same object while it and the defaults are unchanged')
  assert.equal(b.get('boss'), a.get('boss'), 'and so does its parent (a copy for the hydrated child), not a new copy each call')
  const plain = { id: 'p', children: [leaf] } as unknown as TreeNode
  assert.equal(byId(hydrateTree({ ...tree, roots: [plain] } as unknown as TreePayload)).get('p'), plain, 'a full node with unchanged children is the input object itself')
  assert.equal((a.get('gone') as unknown as { charter: string }).charter, '(omitted)', 'positive control: the defaults were applied')
  const c = byId(hydrateTree({ ...tree, archived_defaults: { charter: 'other' } } as unknown as TreePayload))
  assert.notEqual(c.get('gone'), a.get('gone'), 'new defaults hydrate afresh')
  assert.notEqual(c.get('boss'), boss, 'and its parent gets the new child')
})
