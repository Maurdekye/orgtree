// toolbubble.test.tsx: on the Tools tab, a tool the agent's superior lacks can be turned on, and the superiors get it
// too (USER 2026-12-22 mf3c8f7904769 "that shouldnt be a wall for the user", medf4b2b4b619 "it should auto-bubble up
// tool grants like that").
//   §1 every kind of switch is selectable; the line below names who is raised; the save says what to pass up
//   §2 a tool stored on the agent without effect stays that way when something else is saved
//   §3 …and turning it on is a grant; off again takes the grant back and leaves the stored tool alone
//   §4 a draft hire: the same switches, the same line, and the grants stay with the draft
import { FakeServer, flush, inAct, installFetch, mountView } from './harness'
import test from 'node:test'
import type { TestContext } from 'node:test'
import assert from 'node:assert/strict'
import { DraftScopeModal, NodeConfig } from '../src/canvas/modals'
import { raiseTools } from '../src/canvas/toolswitches'
import type { CanvasNode, DraftScope } from '../src/canvas/shared'
import type { TreePayload } from '../src/types'

const none = { bash: true, web: false, edit: true, subagents: true, orgtree_disabled: false, mcp: [] as string[], orgtree: { docket: false } }
const mk = (id: string, parent: string | null, tools: unknown, extra: Record<string, unknown> = {}) =>
  ({ id, title: id, state: 'live', tier: 'opus', parent, children: [], seat: 4, grant: 10, free: 10, charter: '', team_charter: '', turns: [],
     audiences_held: [], lineage: [], scope: { permission_mode: 'acceptEdits', add_dirs: [], tools, org_visibility: 'team' }, ...extra }) as unknown as CanvasNode
const tree = { slug: 'org', dirs: [], tiers: { opus: 4 }, max_top_grant: 100, default_effort: '', effort_default: 'high', cascade_hire: true } as unknown as TreePayload
const world = (stored: unknown = none) => {
  const configured = { permission_mode: 'acceptEdits', add_dirs: [], tools: stored, org_visibility: 'team' }
  const leaf = mk('leaf', 'mid', none, { configured_scope: configured })
  return { leaf, map: new Map([['top', mk('top', null, none)], ['mid', mk('mid', 'top', none)], ['leaf', leaf]]) }
}
function server() {
  const srv = new FakeServer()
  installFetch(srv)
  const real = globalThis.fetch
  const saves: Record<string, any>[] = []
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input)
    if (url.includes('/api/mcp') && !init?.method) return Response.json({ servers: ['alpha', 'voice'], details: [] })
    if (url.endsWith('/scope') && init?.method === 'POST') { saves.push(JSON.parse(String(init.body))); return Response.json({ ok: true }) }
    return real(input, init)
  }) as typeof fetch
  return { saves, restore: () => { globalThis.fetch = real } }
}
async function settings(t: TestContext, stored?: unknown) {
  localStorage.clear()
  const srv = server(), w = world(stored)
  const v = await mountView(<NodeConfig node={w.leaf} map={w.map} tree={tree} slug="org" op={() => Promise.resolve({} as never)} toast={() => {}}
    codexProvider={null} antigravityProvider={null} close={() => {}} />, el => el)
  t.after(async () => { await v.unmount(); srv.restore() })
  await flush()
  await press([...v.el.querySelectorAll<HTMLElement>('[role="tab"]')].find(b => b.textContent?.trim() === 'Tools')!)
  return { el: v.el, saves: srv.saves }
}
const press = (e: HTMLElement) => inAct(async () => { e.click(); await flush() })
const box = (root: ParentNode, label: string) => {
  const row = [...root.querySelectorAll('.set-row')].find(r => r.querySelector('input[type="checkbox"]') && r.textContent?.trim().startsWith(label))
  assert.ok(row, `no switch ${label}`)
  return row!.querySelector<HTMLInputElement>('input[type="checkbox"]')!
}
const save = (el: HTMLElement) => press([...el.querySelectorAll<HTMLButtonElement>('button')].find(b => b.textContent === 'Save')!)
const ALL = ['Browse the web', 'Disabled by Orgtree', 'Docket work', 'voice']

test('§1 a tool the superior lacks is selectable, names who is raised and is saved as a grant', async t => {
  const { el, saves } = await settings(t)
  for (const label of ALL) {
    const input = box(el, label)
    assert.equal(input.disabled, false, `${label} is a wall`)
    assert.equal(input.checked, false, label)
    await press(input)
    assert.equal(box(el, label).checked, true, label)
  }
  const line = el.querySelector('.cascade-warn')!
  assert.match(line.textContent ?? '', /this also raises the agents between you and leaf: mid, top/)
  assert.match(line.getAttribute('title') ?? '', /^mid gains web, Disabled by Orgtree, Docket work, mcp:voice$/m)
  await save(el)
  assert.deepEqual(saves[0]!.raise_tools, { web: true, orgtree_disabled: true, orgtree: { docket: true }, mcp: ['voice'] })
  assert.deepEqual([saves[0]!.tools.web, saves[0]!.tools.mcp, saves[0]!.tools.orgtree.docket], [true, ['voice'], true])
})

const dormant = { ...none, web: true, mcp: ['voice'], orgtree: { docket: true } }
test('§2 a stored tool without effect shows off and is not passed up by saving something else', async t => {
  const { el, saves } = await settings(t, dormant)
  for (const label of ['Browse the web', 'Docket work', 'voice']) assert.equal(box(el, label).checked, false, label)
  await press(box(el, 'Edit files'))
  assert.equal(el.querySelector('.cascade-warn'), null, 'nobody is raised')
  await save(el)
  assert.equal('raise_tools' in saves[0]!, false)
  assert.deepEqual([saves[0]!.tools.edit, saves[0]!.tools.web, saves[0]!.tools.mcp], [false, true, ['voice']], 'what was stored stays stored')
})

test('§3 turning a stored tool on passes up only that one; off again grants nothing', async t => {
  const { el, saves } = await settings(t, dormant)
  await press(box(el, 'voice'))
  assert.equal(box(el, 'voice').checked, true)
  assert.match(el.querySelector('.cascade-warn')!.getAttribute('title') ?? '', /^mid gains mcp:voice$/m)
  await press(box(el, 'voice'))
  assert.equal(box(el, 'voice').checked, false)
  assert.equal(el.querySelector('.cascade-warn'), null)
  await press(box(el, 'voice'))
  await save(el)
  assert.deepEqual(saves[0]!.raise_tools, { mcp: ['voice'] })
  assert.equal('tools' in saves[0]!, false, 'the list itself did not change')
})

test('§4 a draft hire: selectable, named, and kept with the draft', async t => {
  localStorage.clear()
  const srv = server(), { map } = world()
  let saved: DraftScope | undefined
  const open = () => mountView(<DraftScopeModal draft={{ parent: 'mid', tier: 'opus' } as never} map={map} tree={tree} scope={saved ?? null}
    accounts={[]} name="scout" tab="tools" onTab={() => {}} onSave={next => { saved = next }} close={() => {}} />, () => document.body)
  let v = await open()
  t.after(async () => { await v.unmount(); srv.restore() })
  await flush()
  assert.equal(document.querySelector('.cascade-warn'), null, 'what the draft starts with raises nobody')
  for (const label of ALL) { assert.equal(box(document, label).disabled, false, label); await press(box(document, label)) }
  assert.match(document.querySelector('.cascade-warn')?.textContent ?? '', /between you and scout: mid, top/)
  assert.deepEqual(raiseTools(saved!.raise ?? [], saved!.tools), { web: true, orgtree_disabled: true, orgtree: { docket: true }, mcp: ['voice'] })
  await v.unmount()
  v = await open()
  await flush()
  assert.equal(box(document, 'voice').checked, true, 'the draft remembers it')
  assert.ok(document.querySelector('.cascade-warn'))
  await press(box(document, 'voice'))
  assert.deepEqual(raiseTools(saved!.raise ?? [], saved!.tools)?.mcp, undefined)
})
